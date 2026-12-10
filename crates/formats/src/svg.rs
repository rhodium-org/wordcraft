//! SVG icons as graphic items: what a diagram's icon pack holds, drawn by WordCraft itself.
//!
//! Only what icons are made of is read: `path`, `rect`, `circle`, `ellipse`, `line`,
//! `polyline` and `polygon` inside `g` and `svg` (and `use` of one of them), with `transform`,
//! fill and stroke colours from attributes, `style` and simple `<style>` class rules. A gradient
//! fill is drawn in the mean of its first and last colours; partial opacity is mixed with white.
//! Text, images, filters, clips and masks are left out. Everything comes back as paths in a
//! box one unit square, the drawing centred and kept in proportion, so a diagram scales it into
//! the place it draws the icon. An icon file is hostile: its size, nesting, elements, path
//! points and numbers are all capped.

use std::collections::HashMap;

use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use wordcraft_doc::graphic::{GraphicItem, PathSeg};
use wordcraft_doc::props::Rgb;

/// Largest icon file read, bytes.
pub const MAX_BYTES: usize = 1 << 20;
/// Deepest nesting followed.
const MAX_DEPTH: usize = 64;
/// Most shapes drawn from one icon.
const MAX_SHAPES: usize = 5_000;
/// Most path points from one icon.
const MAX_SEGS: usize = 100_000;

/// A 2-D affine transform `[a b c d e f]`: x' = a x + c y + e, y' = b x + d y + f.
type Matrix = [f32; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn mul(m: &Matrix, n: &Matrix) -> Matrix {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

fn apply(m: &Matrix, x: f32, y: f32) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// How much `m` scales lengths, on average.
fn scale_of(m: &Matrix) -> f32 {
    ((m[0] * m[3] - m[1] * m[2]).abs()).sqrt()
}

/// What a shape is painted with: none, a colour, or a gradient by id.
#[derive(Clone, Debug, PartialEq)]
enum Paint {
    None,
    Color(Rgb),
    Ref(String),
    /// `currentColor`
    Current,
}

/// What a shape inherits from its parents.
#[derive(Clone, Debug)]
struct Style {
    m: Matrix,
    fill: Paint,
    stroke: Paint,
    stroke_width: f32,
    opacity: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    hidden: bool,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            m: IDENTITY,
            fill: Paint::Color(Rgb(0, 0, 0)),
            stroke: Paint::None,
            stroke_width: 1.0,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            hidden: false,
        }
    }
}

const NAMED: [(&str, Rgb); 18] = [
    ("black", Rgb(0, 0, 0)),
    ("white", Rgb(255, 255, 255)),
    ("red", Rgb(255, 0, 0)),
    ("green", Rgb(0, 128, 0)),
    ("lime", Rgb(0, 255, 0)),
    ("blue", Rgb(0, 0, 255)),
    ("yellow", Rgb(255, 255, 0)),
    ("orange", Rgb(255, 165, 0)),
    ("purple", Rgb(128, 0, 128)),
    ("gray", Rgb(128, 128, 128)),
    ("grey", Rgb(128, 128, 128)),
    ("silver", Rgb(192, 192, 192)),
    ("navy", Rgb(0, 0, 128)),
    ("teal", Rgb(0, 128, 128)),
    ("maroon", Rgb(128, 0, 0)),
    ("olive", Rgb(128, 128, 0)),
    ("aqua", Rgb(0, 255, 255)),
    ("fuchsia", Rgb(255, 0, 255)),
];

fn color(s: &str) -> Option<Rgb> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        let digit = |i: usize, n: usize| hex.get(i..i + n).and_then(|h| u8::from_str_radix(h, 16).ok());
        return match hex.len() {
            3 | 4 => Some(Rgb(digit(0, 1)? * 17, digit(1, 1)? * 17, digit(2, 1)? * 17)),
            6 | 8 => Some(Rgb(digit(0, 2)?, digit(2, 2)?, digit(4, 2)?)),
            _ => None,
        };
    }
    if let Some(inner) = s.strip_prefix("rgb(").or_else(|| s.strip_prefix("rgba(")).and_then(|r| r.strip_suffix(')')) {
        let mut parts = inner.split(',').map(|p| {
            let p = p.trim();
            match p.strip_suffix('%') {
                Some(pc) => pc.trim().parse::<f32>().ok().map(|v| v * 2.55),
                None => p.parse::<f32>().ok(),
            }
        });
        let mut next = || parts.next().flatten().map(|v| v.clamp(0.0, 255.0) as u8);
        return Some(Rgb(next()?, next()?, next()?));
    }
    let lower = s.to_ascii_lowercase();
    NAMED.iter().find(|(n, _)| *n == lower).map(|(_, c)| *c)
}

fn paint(s: &str) -> Option<Paint> {
    let s = s.trim();
    if s == "none" || s == "transparent" {
        return Some(Paint::None);
    }
    if s == "currentColor" {
        return Some(Paint::Current);
    }
    if let Some(id) = s.strip_prefix("url(").and_then(|r| r.split(')').next()) {
        let id = id.trim().trim_matches(['\'', '"']).trim_start_matches('#');
        return Some(Paint::Ref(id.to_string()));
    }
    color(s).map(Paint::Color)
}

fn number(s: &str) -> Option<f32> {
    let t = s.trim().trim_end_matches("px").trim_end_matches("pt");
    t.parse::<f32>().ok().filter(|v| v.is_finite())
}

/// The numbers in `s`, as SVG writes them: `1.5.5` is two, `1-2` is two, `1e3` one.
fn numbers(s: &str, max: usize) -> Vec<f32> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() && out.len() < max {
        let c = b.get(i).copied().unwrap_or(0);
        if !(c.is_ascii_digit() || c == b'-' || c == b'+' || c == b'.') {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        let mut dot = c == b'.';
        let mut exp = false;
        while let Some(&d) = b.get(i) {
            let prev = b.get(i - 1).copied().unwrap_or(0);
            let ok = d.is_ascii_digit()
                || (d == b'.' && !dot && !exp)
                || ((d == b'e' || d == b'E') && !exp)
                || ((d == b'-' || d == b'+') && (prev == b'e' || prev == b'E'));
            if !ok {
                break;
            }
            dot |= d == b'.';
            exp |= d == b'e' || d == b'E';
            i += 1;
        }
        if let Some(v) = s.get(start..i).and_then(|t| t.parse::<f32>().ok()).filter(|v| v.is_finite()) {
            out.push(v);
        }
    }
    out
}

fn transform(s: &str) -> Matrix {
    let mut m = IDENTITY;
    for part in s.split(')').take(32) {
        let Some((name, args)) = part.split_once('(') else { continue };
        let a = numbers(args, 6);
        let get = |i: usize, d: f32| a.get(i).copied().unwrap_or(d);
        let t = match name.trim().trim_start_matches(',').trim() {
            "matrix" if a.len() == 6 => [get(0, 1.0), get(1, 0.0), get(2, 0.0), get(3, 1.0), get(4, 0.0), get(5, 0.0)],
            "translate" => [1.0, 0.0, 0.0, 1.0, get(0, 0.0), get(1, 0.0)],
            "scale" => {
                let sx = get(0, 1.0);
                [sx, 0.0, 0.0, get(1, sx), 0.0, 0.0]
            }
            "rotate" => {
                let (r, cx, cy) = (get(0, 0.0).to_radians(), get(1, 0.0), get(2, 0.0));
                let (sin, cos) = r.sin_cos();
                let rot = [cos, sin, -sin, cos, 0.0, 0.0];
                mul(&mul(&[1.0, 0.0, 0.0, 1.0, cx, cy], &rot), &[1.0, 0.0, 0.0, 1.0, -cx, -cy])
            }
            "skewX" => [1.0, 0.0, get(0, 0.0).to_radians().tan(), 1.0, 0.0, 0.0],
            "skewY" => [1.0, get(0, 0.0).to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => IDENTITY,
        };
        m = mul(&m, &t);
    }
    if m.iter().all(|v| v.is_finite()) { m } else { IDENTITY }
}

/// A path's outline in its own coordinates.
fn path_data(d: &str) -> Vec<PathSeg> {
    let mut out: Vec<PathSeg> = Vec::new();
    let (mut x, mut y, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    // The last control point, for `S` and `T`.
    let mut last_c: Option<(f32, f32)> = None;
    let mut last_q: Option<(f32, f32)> = None;
    let bytes = d.as_bytes();
    let mut i = 0;
    while i < bytes.len() && out.len() < MAX_SEGS {
        let c = bytes.get(i).copied().unwrap_or(0) as char;
        if !c.is_ascii_alphabetic() {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while bytes.get(end).is_some_and(|b| !(b.is_ascii_alphabetic() && *b != b'e' && *b != b'E')) {
            end += 1;
        }
        i = end;
        let args = numbers(d.get(start..end).unwrap_or(""), MAX_SEGS * 2);
        let rel = c.is_ascii_lowercase();
        let n = match c.to_ascii_uppercase() {
            'M' | 'L' | 'T' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'S' | 'Q' => 4,
            'A' => 7,
            _ => 0,
        };
        let up = c.to_ascii_uppercase();
        if up == 'Z' {
            out.push(PathSeg::Close);
            x = sx;
            y = sy;
            last_c = None;
            last_q = None;
            continue;
        }
        if n == 0 {
            continue;
        }
        for (k, a) in args.chunks_exact(n).enumerate() {
            let at = |j: usize| a.get(j).copied().unwrap_or(0.0);
            let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
            let mut cubic = None;
            let mut quad = None;
            match up {
                'M' if k == 0 => {
                    x = ox + at(0);
                    y = oy + at(1);
                    sx = x;
                    sy = y;
                    out.push(PathSeg::Move(x, y));
                }
                // Further pairs after M are lines.
                'M' | 'L' => {
                    x = ox + at(0);
                    y = oy + at(1);
                    out.push(PathSeg::Line(x, y));
                }
                'H' => {
                    x = if rel { x + at(0) } else { at(0) };
                    out.push(PathSeg::Line(x, y));
                }
                'V' => {
                    y = if rel { y + at(0) } else { at(0) };
                    out.push(PathSeg::Line(x, y));
                }
                'C' => {
                    let (c1, c2, p) = ((ox + at(0), oy + at(1)), (ox + at(2), oy + at(3)), (ox + at(4), oy + at(5)));
                    out.push(PathSeg::Cubic(c1.0, c1.1, c2.0, c2.1, p.0, p.1));
                    cubic = Some(c2);
                    (x, y) = p;
                }
                'S' => {
                    let c1 = last_c.map_or((x, y), |(cx, cy)| (2.0 * x - cx, 2.0 * y - cy));
                    let (c2, p) = ((ox + at(0), oy + at(1)), (ox + at(2), oy + at(3)));
                    out.push(PathSeg::Cubic(c1.0, c1.1, c2.0, c2.1, p.0, p.1));
                    cubic = Some(c2);
                    (x, y) = p;
                }
                'Q' | 'T' => {
                    let (q, p) = if up == 'Q' {
                        ((ox + at(0), oy + at(1)), (ox + at(2), oy + at(3)))
                    } else {
                        (last_q.map_or((x, y), |(qx, qy)| (2.0 * x - qx, 2.0 * y - qy)), (ox + at(0), oy + at(1)))
                    };
                    let c1 = (x + 2.0 / 3.0 * (q.0 - x), y + 2.0 / 3.0 * (q.1 - y));
                    let c2 = (p.0 + 2.0 / 3.0 * (q.0 - p.0), p.1 + 2.0 / 3.0 * (q.1 - p.1));
                    out.push(PathSeg::Cubic(c1.0, c1.1, c2.0, c2.1, p.0, p.1));
                    quad = Some(q);
                    (x, y) = p;
                }
                'A' => {
                    let p = (ox + at(5), oy + at(6));
                    arc(&mut out, (x, y), at(0), at(1), at(2), at(3) != 0.0, at(4) != 0.0, p);
                    (x, y) = p;
                }
                _ => {}
            }
            last_c = cubic;
            last_q = quad;
            if out.len() >= MAX_SEGS {
                break;
            }
        }
    }
    out
}

/// An elliptical arc from `p0` to `p1` as cubic curves (SVG 1.1 F.6.5).
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Vec<PathSeg>, p0: (f32, f32), rx: f32, ry: f32, rot: f32, large: bool, sweep: bool, p1: (f32, f32)) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-6 || ry < 1e-6 || (p0.0 - p1.0).abs() + (p0.1 - p1.1).abs() < 1e-6 {
        out.push(PathSeg::Line(p1.0, p1.1));
        return;
    }
    let (sin, cos) = rot.to_radians().sin_cos();
    let (dx, dy) = ((p0.0 - p1.0) / 2.0, (p0.1 - p1.1) / 2.0);
    let (x1, y1) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let l = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if l > 1.0 {
        rx *= l.sqrt();
        ry *= l.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = if den > 0.0 { (num / den).max(0.0).sqrt() } else { 0.0 };
    if large == sweep {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (cos * cx1 - sin * cy1 + (p0.0 + p1.0) / 2.0, sin * cx1 + cos * cy1 + (p0.1 + p1.1) / 2.0);
    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
    let t1 = angle(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dt = angle((x1 - cx1) / rx, (y1 - cy1) / ry, (-x1 - cx1) / rx, (-y1 - cy1) / ry);
    if !sweep && dt > 0.0 {
        dt -= std::f32::consts::TAU;
    } else if sweep && dt < 0.0 {
        dt += std::f32::consts::TAU;
    }
    if !(t1.is_finite() && dt.is_finite()) {
        out.push(PathSeg::Line(p1.0, p1.1));
        return;
    }
    let parts = ((dt.abs() / std::f32::consts::FRAC_PI_2).ceil() as usize).clamp(1, 4);
    let step = dt / parts as f32;
    let e = 4.0 / 3.0 * (step / 4.0).tan();
    let point = |t: f32| {
        let (s, c) = t.sin_cos();
        (cx + rx * c * cos - ry * s * sin, cy + rx * c * sin + ry * s * cos)
    };
    let deriv = |t: f32| {
        let (s, c) = t.sin_cos();
        (-rx * s * cos - ry * c * sin, -rx * s * sin + ry * c * cos)
    };
    let mut t = t1;
    for i in 0..parts {
        let t2 = t + step;
        let (a, b) = (point(t), point(t2));
        let (da, db) = (deriv(t), deriv(t2));
        let end = if i + 1 == parts { p1 } else { b };
        out.push(PathSeg::Cubic(a.0 + e * da.0, a.1 + e * da.1, b.0 - e * db.0, b.1 - e * db.1, end.0, end.1));
        t = t2;
    }
}

/// An ellipse as four cubic curves.
fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<PathSeg> {
    let (kx, ky) = (0.5523 * rx, 0.5523 * ry);
    vec![
        PathSeg::Move(cx + rx, cy),
        PathSeg::Cubic(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry),
        PathSeg::Cubic(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy),
        PathSeg::Cubic(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry),
        PathSeg::Cubic(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy),
        PathSeg::Close,
    ]
}

fn rect(x: f32, y: f32, w: f32, h: f32, rx: f32, ry: f32) -> Vec<PathSeg> {
    let (rx, ry) = (rx.clamp(0.0, w / 2.0), ry.clamp(0.0, h / 2.0));
    if rx <= 0.0 || ry <= 0.0 {
        return vec![PathSeg::Move(x, y), PathSeg::Line(x + w, y), PathSeg::Line(x + w, y + h), PathSeg::Line(x, y + h), PathSeg::Close];
    }
    let (kx, ky) = (0.5523 * rx, 0.5523 * ry);
    vec![
        PathSeg::Move(x + rx, y),
        PathSeg::Line(x + w - rx, y),
        PathSeg::Cubic(x + w - rx + kx, y, x + w, y + ry - ky, x + w, y + ry),
        PathSeg::Line(x + w, y + h - ry),
        PathSeg::Cubic(x + w, y + h - ry + ky, x + w - rx + kx, y + h, x + w - rx, y + h),
        PathSeg::Line(x + rx, y + h),
        PathSeg::Cubic(x + rx - kx, y + h, x, y + h - ry + ky, x, y + h - ry),
        PathSeg::Line(x, y + ry),
        PathSeg::Cubic(x, y + ry - ky, x + rx - kx, y, x + rx, y),
        PathSeg::Close,
    ]
}

/// A start tag's attributes, by local name.
fn attrs(e: &BytesStart<'_>) -> HashMap<String, String> {
    e.attributes()
        .with_checks(false)
        .flatten()
        .take(64)
        .map(|a| {
            let v = a
                .normalized_value(XmlVersion::Explicit1_0)
                .map(|c| c.into_owned())
                .unwrap_or_else(|_| String::from_utf8_lossy(&a.value).into_owned());
            (String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned(), v)
        })
        .collect()
}

/// `prop: value; …` as pairs.
fn declarations(s: &str) -> Vec<(String, String)> {
    s.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).take(64).collect()
}

/// The class rules of `<style>` text: `.a, .b { fill: #fff }`.
fn css(text: &str, rules: &mut HashMap<String, Vec<(String, String)>>) {
    let mut rest = text;
    for _ in 0..1_000 {
        let Some((selectors, after)) = rest.split_once('{') else { break };
        let Some((body, next)) = after.split_once('}') else { break };
        let decls = declarations(body);
        for sel in selectors.split(',') {
            if let Some(class) = sel.trim().strip_prefix('.').filter(|c| c.chars().all(|ch| ch.is_alphanumeric() || ch == '-' || ch == '_')) {
                rules.entry(class.to_string()).or_default().extend(decls.iter().cloned());
            }
        }
        rest = next;
    }
}

/// The element's own presentation, in CSS order: attributes, class rules, then `style`.
fn own_style(a: &HashMap<String, String>, rules: &HashMap<String, Vec<(String, String)>>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = ["fill", "stroke", "stroke-width", "opacity", "fill-opacity", "stroke-opacity", "display", "visibility"]
        .iter()
        .filter_map(|k| a.get(*k).map(|v| (k.to_string(), v.clone())))
        .collect();
    for class in a.get("class").map(|c| c.split_whitespace().collect::<Vec<_>>()).unwrap_or_default() {
        if let Some(d) = rules.get(class) {
            out.extend(d.iter().cloned());
        }
    }
    if let Some(s) = a.get("style") {
        out.extend(declarations(s));
    }
    out
}

fn inherit(parent: &Style, a: &HashMap<String, String>, rules: &HashMap<String, Vec<(String, String)>>) -> Style {
    let mut s = parent.clone();
    if let Some(t) = a.get("transform") {
        s.m = mul(&parent.m, &transform(t));
    }
    for (k, v) in own_style(a, rules) {
        match k.as_str() {
            "fill" => s.fill = paint(&v).unwrap_or(s.fill),
            "stroke" => s.stroke = paint(&v).unwrap_or(s.stroke),
            "stroke-width" => s.stroke_width = number(&v).unwrap_or(s.stroke_width).max(0.0),
            "opacity" => s.opacity *= number(&v).unwrap_or(1.0).clamp(0.0, 1.0),
            "fill-opacity" => s.fill_opacity = number(&v).unwrap_or(1.0).clamp(0.0, 1.0),
            "stroke-opacity" => s.stroke_opacity = number(&v).unwrap_or(1.0).clamp(0.0, 1.0),
            "display" if v.trim() == "none" => s.hidden = true,
            "visibility" if v.trim() == "hidden" => s.hidden = true,
            _ => {}
        }
    }
    s
}

/// `c` seen through `opacity` over white.
fn over_white(c: Rgb, opacity: f32) -> Rgb {
    let mix = |v: u8| (255.0 - (255.0 - f32::from(v)) * opacity).round().clamp(0.0, 255.0) as u8;
    Rgb(mix(c.0), mix(c.1), mix(c.2))
}

/// A shape's outline, in its own coordinates, from its element.
fn outline(name: &str, a: &HashMap<String, String>) -> Option<Vec<PathSeg>> {
    let n = |k: &str| a.get(k).and_then(|v| number(v)).unwrap_or(0.0);
    let segs = match name {
        "path" => path_data(a.get("d")?),
        "rect" => {
            let (rx, ry) = match (a.get("rx").and_then(|v| number(v)), a.get("ry").and_then(|v| number(v))) {
                (Some(x), Some(y)) => (x, y),
                (Some(x), None) => (x, x),
                (None, Some(y)) => (y, y),
                (None, None) => (0.0, 0.0),
            };
            if n("width") <= 0.0 || n("height") <= 0.0 {
                return None;
            }
            rect(n("x"), n("y"), n("width"), n("height"), rx, ry)
        }
        "circle" => ellipse(n("cx"), n("cy"), n("r"), n("r")),
        "ellipse" => ellipse(n("cx"), n("cy"), n("rx"), n("ry")),
        "line" => vec![PathSeg::Move(n("x1"), n("y1")), PathSeg::Line(n("x2"), n("y2"))],
        "polyline" | "polygon" => {
            let p = numbers(a.get("points")?, MAX_SEGS * 2);
            let mut segs: Vec<PathSeg> = p
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .map(|(i, [x, y])| if i == 0 { PathSeg::Move(*x, *y) } else { PathSeg::Line(*x, *y) })
                .collect();
            if name == "polygon" {
                segs.push(PathSeg::Close);
            }
            segs
        }
        _ => return None,
    };
    (!segs.is_empty()).then_some(segs)
}

fn transformed(segs: &[PathSeg], m: &Matrix) -> Vec<PathSeg> {
    segs.iter()
        .map(|s| match *s {
            PathSeg::Move(x, y) => {
                let (x, y) = apply(m, x, y);
                PathSeg::Move(x, y)
            }
            PathSeg::Line(x, y) => {
                let (x, y) = apply(m, x, y);
                PathSeg::Line(x, y)
            }
            PathSeg::Cubic(a, b, c, d, e, f) => {
                let ((a, b), (c, d), (e, f)) = (apply(m, a, b), apply(m, c, d), apply(m, e, f));
                PathSeg::Cubic(a, b, c, d, e, f)
            }
            PathSeg::Close => PathSeg::Close,
        })
        .collect()
}

/// A gradient being read: its id, the gradient it takes its stops from, and its stops' colours.
#[derive(Default)]
struct Gradient {
    href: Option<String>,
    stops: Vec<Rgb>,
}

/// The mean colour of a gradient's first and last stops (following `href` a few times).
fn gradient_color(id: &str, all: &HashMap<String, Gradient>) -> Option<Rgb> {
    let mut id = id.to_string();
    for _ in 0..8 {
        let g = all.get(&id)?;
        if let (Some(a), Some(b)) = (g.stops.first(), g.stops.last()) {
            let avg = |x: u8, y: u8| ((u16::from(x) + u16::from(y)) / 2) as u8;
            return Some(Rgb(avg(a.0, b.0), avg(a.1, b.1), avg(a.2, b.2)));
        }
        id = g.href.clone()?;
    }
    None
}

/// A shape found while reading, before gradients are known.
struct Found {
    segs: Vec<PathSeg>,
    style: Style,
}

/// What has been read of an icon so far.
#[derive(Default)]
struct Reading {
    stack: Vec<Style>,
    /// Inside `defs`, `clipPath`, `mask`, `symbol`, `title`, a gradient…: how deep, while nothing
    /// there is drawn.
    skip: usize,
    rules: HashMap<String, Vec<(String, String)>>,
    in_style: bool,
    gradients: HashMap<String, Gradient>,
    gradient: Option<String>,
    /// Shapes in `defs` with an id, for `use`.
    defs: HashMap<String, (String, HashMap<String, String>)>,
    found: Vec<Found>,
    view: Option<[f32; 4]>,
    size: Option<(f32, f32)>,
}

impl Reading {
    fn end(&mut self) {
        if self.skip > 0 {
            self.skip -= 1;
            if self.skip == 0 {
                self.gradient = None;
            }
        } else {
            self.stack.pop();
        }
        self.in_style = false;
    }

    /// Enters an element (and, for an empty one, leaves it at once).
    fn start(&mut self, name: &str, a: HashMap<String, String>, empty: bool) {
        let open = usize::from(!empty);
        // Gradients, their stops and style sheets are read wherever they are.
        match name {
            "linearGradient" | "radialGradient" => {
                let id = a.get("id").cloned().unwrap_or_default();
                let href = a.get("href").map(|h| h.trim_start_matches('#').to_string());
                self.gradients.insert(id.clone(), Gradient { href, stops: Vec::new() });
                if !empty {
                    self.gradient = Some(id);
                }
                self.skip += open;
                return;
            }
            "stop" => {
                self.stop(&a);
                self.skip += open;
                return;
            }
            "style" => {
                self.in_style = !empty;
                self.skip += open;
                return;
            }
            _ => {}
        }
        if self.skip > 0 {
            if let Some(id) = a.get("id") {
                self.defs.insert(id.clone(), (name.to_string(), a.clone()));
            }
            self.skip += open;
            return;
        }
        let parent = self.stack.last().cloned().unwrap_or_default();
        match name {
            "svg" if self.stack.is_empty() => {
                self.view = a.get("viewBox").map(|v| numbers(v, 4)).and_then(|v| Some([*v.first()?, *v.get(1)?, *v.get(2)?, *v.get(3)?]));
                self.size = a.get("width").and_then(|v| number(v)).zip(a.get("height").and_then(|v| number(v)));
                let style = inherit(&parent, &a, &self.rules);
                self.push(style, empty);
            }
            "defs" | "clipPath" | "mask" | "symbol" | "pattern" | "marker" | "title" | "desc" | "metadata" | "filter" | "text" | "image"
            | "foreignObject" => {
                self.skip += open;
            }
            "use" => {
                self.use_shape(&parent, &a);
                self.push(parent, empty);
            }
            _ => {
                let style = inherit(&parent, &a, &self.rules);
                if let Some(segs) = outline(name, &a).filter(|_| !style.hidden) {
                    self.found.push(Found { segs: transformed(&segs, &style.m), style: style.clone() });
                }
                self.push(style, empty);
            }
        }
    }

    fn push(&mut self, style: Style, empty: bool) {
        if !empty {
            self.stack.push(style);
        }
    }

    fn stop(&mut self, a: &HashMap<String, String>) {
        let mut c = a.get("stop-color").and_then(|v| color(v));
        if let Some(s) = a.get("style") {
            for (k, v) in declarations(s) {
                if k == "stop-color" {
                    c = color(&v).or(c);
                }
            }
        }
        if let (Some(c), Some(g)) = (c, self.gradient.as_ref().and_then(|id| self.gradients.get_mut(id))) {
            g.stops.push(c);
        }
    }

    /// `<use href="#id">` of a shape kept in `defs`.
    fn use_shape(&mut self, parent: &Style, a: &HashMap<String, String>) {
        let mut style = inherit(parent, a, &self.rules);
        let at = |k: &str| a.get(k).and_then(|v| number(v)).unwrap_or(0.0);
        style.m = mul(&style.m, &[1.0, 0.0, 0.0, 1.0, at("x"), at("y")]);
        let target = a.get("href").map(|h| h.trim_start_matches('#').to_string());
        if let Some((name, ta)) = target.and_then(|t| self.defs.get(&t)) {
            let style = inherit(&style, ta, &self.rules);
            if let Some(segs) = outline(name, ta).filter(|_| !style.hidden) {
                self.found.push(Found { segs: transformed(&segs, &style.m), style });
            }
        }
    }

    /// The shapes as items, painted now that every gradient is known.
    fn items(self) -> (Vec<GraphicItem>, Option<[f32; 4]>, Option<(f32, f32)>) {
        let resolve = |p: &Paint, opacity: f32| -> Option<Rgb> {
            let c = match p {
                Paint::None => return None,
                Paint::Color(c) => *c,
                Paint::Current => Rgb(0, 0, 0),
                Paint::Ref(id) => gradient_color(id, &self.gradients)?,
            };
            (opacity > 0.02).then(|| over_white(c, opacity))
        };
        let mut items = Vec::new();
        for f in &self.found {
            let s = &f.style;
            let fill = resolve(&s.fill, s.opacity * s.fill_opacity);
            let stroke = resolve(&s.stroke, s.opacity * s.stroke_opacity);
            if fill.is_some() || stroke.is_some() {
                items.push(GraphicItem::Path { segs: f.segs.clone(), fill, stroke, stroke_width: s.stroke_width * scale_of(&s.m) });
            }
        }
        (items, self.view, self.size)
    }
}

/// An SVG icon as paths in a box one unit square, centred and in proportion.
pub fn icon_items(svg: &[u8]) -> Result<Vec<GraphicItem>, String> {
    if svg.len() > MAX_BYTES {
        return Err("an icon is at most 1 MB".into());
    }
    let mut r = quick_xml::Reader::from_reader(svg);
    let cfg = r.config_mut();
    cfg.check_end_names = false;
    cfg.allow_unmatched_ends = true;
    let mut buf = Vec::new();
    let mut reading = Reading::default();
    let mut seen = 0usize;
    loop {
        buf.clear();
        let (e, empty) = match r.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => (e.into_owned(), false),
            Ok(Event::Empty(e)) => (e.into_owned(), true),
            Ok(Event::End(_)) => {
                reading.end();
                continue;
            }
            Ok(Event::Text(t)) if reading.in_style => {
                css(&t.decode().map(|c| c.into_owned()).unwrap_or_default(), &mut reading.rules);
                continue;
            }
            Ok(Event::CData(t)) if reading.in_style => {
                css(&String::from_utf8_lossy(&t), &mut reading.rules);
                continue;
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("not an SVG file: {e}")),
            Ok(_) => continue,
        };
        seen += 1;
        if seen > MAX_SHAPES * 4 || reading.stack.len() + reading.skip > MAX_DEPTH || reading.found.len() >= MAX_SHAPES {
            break;
        }
        let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
        reading.start(&name, attrs(&e), empty);
    }
    let (mut items, view, size) = reading.items();
    if items.is_empty() {
        return Err("nothing an icon can show".into());
    }
    // Into the unit box, by the view box (or the size, or the drawing's own extent).
    let [vx, vy, vw, vh] = view.or_else(|| size.map(|(w, h)| [0.0, 0.0, w, h])).or_else(|| extent(&items)).unwrap_or([0.0, 0.0, 1.0, 1.0]);
    if !(vw > 0.0 && vh > 0.0 && [vx, vy, vw, vh].iter().all(|v| v.is_finite())) {
        return Err("an icon without a size".into());
    }
    let k = 1.0 / vw.max(vh);
    let (dx, dy) = ((1.0 - vw * k) / 2.0 - vx * k, (1.0 - vh * k) / 2.0 - vy * k);
    let m = [k, 0.0, 0.0, k, dx, dy];
    for it in &mut items {
        if let GraphicItem::Path { segs, stroke_width, .. } = it {
            *segs = transformed(segs, &m);
            *stroke_width *= k;
        }
    }
    Ok(items)
}

/// The box around every point of `items`.
fn extent(items: &[GraphicItem]) -> Option<[f32; 4]> {
    let mut b = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for it in items {
        if let GraphicItem::Path { segs, .. } = it {
            for s in segs {
                let pts: &[(f32, f32)] = &match *s {
                    PathSeg::Move(x, y) | PathSeg::Line(x, y) => vec![(x, y)],
                    PathSeg::Cubic(a, b, c, d, e, f) => vec![(a, b), (c, d), (e, f)],
                    PathSeg::Close => vec![],
                };
                for (x, y) in pts {
                    b = [b[0].min(*x), b[1].min(*y), b[2].max(*x), b[3].max(*y)];
                }
            }
        }
    }
    b.iter().all(|v| v.is_finite()).then(|| [b[0], b[1], b[2] - b[0], b[3] - b[1]])
}

/// The SVG files in a zip (a vendor's icon download), by path inside it: at most `max_files`
/// of at most [`MAX_BYTES`] each, and `max_total` bytes in all.
pub fn svgs_in_zip(bytes: &[u8], max_files: usize, max_total: u64) -> Result<Vec<(String, Vec<u8>)>, String> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("not a zip file: {e}"))?;
    let mut out = Vec::new();
    let mut total = 0u64;
    for i in 0..z.len() {
        if out.len() >= max_files {
            break;
        }
        let Ok(mut f) = z.by_index(i) else { continue };
        let name = f.name().to_string();
        if !name.to_ascii_lowercase().ends_with(".svg") || f.is_dir() || name.contains("__MACOSX") {
            continue;
        }
        if f.size() > MAX_BYTES as u64 || total + f.size() > max_total {
            continue;
        }
        let mut data = Vec::new();
        if (&mut f).take(MAX_BYTES as u64 + 1).read_to_end(&mut data).is_err() || data.len() > MAX_BYTES {
            continue;
        }
        total += data.len() as u64;
        out.push((name, data));
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
