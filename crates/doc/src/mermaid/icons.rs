//! The icons an architecture diagram draws its services and groups with.
//!
//! WordCraft's own icons are drawn here, in code, for kinds of thing rather than for any
//! vendor's products: a server, a database, a function, a queue… They are original drawings,
//! in WordCraft's own colours. A vendor's icons come from an icon pack the person installs
//! (`diagram.installIconPack`), never with WordCraft: a name with a pack's prefix (`aws:lambda`)
//! is looked up there, and drawn as the pack draws it. A name nothing knows is drawn as a
//! plain box, so a diagram never fails for want of an icon.

use crate::graphic::{GraphicItem, PathSeg};
use crate::para::ShapeKind;
use crate::props::Rgb;

/// Looks an icon up by its name in the installed packs: its items in a box one unit square.
pub type IconLookup<'a> = &'a dyn Fn(&str) -> Option<Vec<GraphicItem>>;

const INK: Rgb = Rgb(0x33, 0x41, 0x55);
const BLUE: Rgb = Rgb(0x25, 0x63, 0xEB);
const SKY: Rgb = Rgb(0xDB, 0xEA, 0xFE);
const GREEN: Rgb = Rgb(0x05, 0x96, 0x69);
const MINT: Rgb = Rgb(0xD1, 0xFA, 0xE5);
const AMBER: Rgb = Rgb(0xD9, 0x77, 0x06);
const SAND: Rgb = Rgb(0xFE, 0xF3, 0xC7);
const VIOLET: Rgb = Rgb(0x7C, 0x3A, 0xED);
const LILAC: Rgb = Rgb(0xED, 0xE9, 0xFE);
const ROSE: Rgb = Rgb(0xE1, 0x1D, 0x48);
const BLUSH: Rgb = Rgb(0xFF, 0xE4, 0xE6);
const SLATE: Rgb = Rgb(0x64, 0x74, 0x8B);
const MIST: Rgb = Rgb(0xF1, 0xF5, 0xF9);
const WHITE: Rgb = Rgb(0xFF, 0xFF, 0xFF);

/// Draws into a box one unit square, mapped onto a rectangle on the page.
struct Pen<'a> {
    out: &'a mut Vec<GraphicItem>,
    r: [f32; 4],
}

impl Pen<'_> {
    fn p(&self, x: f32, y: f32) -> (f32, f32) {
        (self.r[0] + x * self.r[2], self.r[1] + y * self.r[3])
    }
    fn w(&self, w: f32) -> f32 {
        w * self.r[2].min(self.r[3]) / 48.0
    }
    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, fill: Rgb, line: Rgb) {
        let (a, b) = (self.p(x0, y0), self.p(x1, y1));
        let w = self.w(2.0);
        self.out.push(GraphicItem::Shape {
            rect: [a.0, a.1, b.0 - a.0, b.1 - a.1],
            kind: ShapeKind::Rectangle,
            fill: Some(fill),
            stroke: Some(line),
            stroke_width: w,
        });
    }
    fn round(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, fill: Rgb, line: Rgb) {
        let (a, b) = (self.p(x0, y0), self.p(x1, y1));
        let w = self.w(2.0);
        self.out.push(GraphicItem::Shape {
            rect: [a.0, a.1, b.0 - a.0, b.1 - a.1],
            kind: ShapeKind::RoundedRectangle,
            fill: Some(fill),
            stroke: Some(line),
            stroke_width: w,
        });
    }
    fn circle(&mut self, cx: f32, cy: f32, r: f32, fill: Option<Rgb>, line: Rgb) {
        let (a, b) = (self.p(cx - r, cy - r), self.p(cx + r, cy + r));
        let w = self.w(2.0);
        self.out.push(GraphicItem::Shape {
            rect: [a.0, a.1, b.0 - a.0, b.1 - a.1],
            kind: ShapeKind::Ellipse,
            fill,
            stroke: Some(line),
            stroke_width: w,
        });
    }
    fn poly(&mut self, pts: &[(f32, f32)], fill: Option<Rgb>, line: Option<Rgb>) {
        let mut segs: Vec<PathSeg> = pts
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                let (x, y) = self.p(*x, *y);
                if i == 0 { PathSeg::Move(x, y) } else { PathSeg::Line(x, y) }
            })
            .collect();
        if fill.is_some() {
            segs.push(PathSeg::Close);
        }
        let w = self.w(2.0);
        self.out.push(GraphicItem::Path { segs, fill, stroke: line, stroke_width: w });
    }
    fn line(&mut self, pts: &[(f32, f32)], line: Rgb) {
        self.poly(pts, None, Some(line));
    }
}

/// The kinds of thing WordCraft draws, and the names each is known by.
const KINDS: &[(&str, &[&str])] = &[
    ("server", &["server", "compute", "vm", "instance", "host", "machine"]),
    ("database", &["database", "db", "sql", "rdbms", "postgres", "mysql", "table"]),
    ("disk", &["disk", "volume", "block-storage", "drive", "ssd"]),
    ("storage", &["storage", "bucket", "object-storage", "blob", "files", "archive"]),
    ("internet", &["internet", "globe", "web", "www", "public"]),
    ("cloud", &["cloud", "region", "zone", "provider"]),
    ("function", &["function", "lambda", "serverless", "faas", "code"]),
    ("container", &["container", "docker", "image", "task"]),
    ("cluster", &["cluster", "kubernetes", "k8s", "orchestrator", "nodes"]),
    ("pod", &["pod", "replica", "deployment", "workload"]),
    ("queue", &["queue", "messaging", "message", "bus", "topic", "stream", "events", "pubsub", "kafka"]),
    ("balancer", &["loadbalancer", "load-balancer", "lb", "balancer", "ingress", "proxy"]),
    ("cdn", &["cdn", "edge", "cache-edge"]),
    ("gateway", &["gateway", "api", "api-gateway", "endpoint", "router"]),
    ("dns", &["dns", "domain", "name"]),
    ("user", &["user", "users", "client", "person", "actor", "customer"]),
    ("security", &["security", "lock", "iam", "identity", "auth", "key", "secret", "vault", "firewall"]),
    ("network", &["network", "vpc", "subnet", "vnet", "lan"]),
    ("monitor", &["monitor", "monitoring", "metrics", "logs", "logging", "observability", "alarm"]),
    ("cache", &["cache", "redis", "memcached", "memory"]),
    ("mobile", &["mobile", "phone", "app"]),
    ("browser", &["browser", "frontend", "website", "spa", "laptop", "desktop"]),
];

/// The kind WordCraft draws for `name`, if any.
pub fn kind(name: &str) -> Option<&'static str> {
    let n = name.trim().to_ascii_lowercase().replace(['_', ' '], "-");
    KINDS.iter().find(|(_, names)| names.contains(&n.as_str())).map(|(k, _)| *k)
}

/// Every name WordCraft's own icons go by, for listing.
pub fn builtin_names() -> Vec<&'static str> {
    KINDS.iter().flat_map(|(_, names)| names.iter().copied()).collect()
}

/// Draws icon `name` in `r`: from a pack (`prefix:name`), WordCraft's own, or a plain box.
pub fn draw(out: &mut Vec<GraphicItem>, name: &str, r: [f32; 4], lookup: IconLookup) {
    if name.contains(':')
        && let Some(items) = lookup(name)
    {
        place(out, items, r);
        return;
    }
    let kind = kind(name).or_else(|| name.rsplit(':').next().and_then(kind));
    draw_kind(&mut Pen { out, r }, kind.unwrap_or(""));
}

/// `items`, drawn in a box one unit square, moved into `r`.
fn place(out: &mut Vec<GraphicItem>, items: Vec<GraphicItem>, r: [f32; 4]) {
    let k = r[2].min(r[3]);
    let (ox, oy) = (r[0] + (r[2] - k) / 2.0, r[1] + (r[3] - k) / 2.0);
    let map = |x: f32, y: f32| (ox + x * k, oy + y * k);
    for it in items {
        out.push(match it {
            GraphicItem::Path { segs, fill, stroke, stroke_width } => GraphicItem::Path {
                segs: segs
                    .into_iter()
                    .map(|s| match s {
                        PathSeg::Move(x, y) => {
                            let (x, y) = map(x, y);
                            PathSeg::Move(x, y)
                        }
                        PathSeg::Line(x, y) => {
                            let (x, y) = map(x, y);
                            PathSeg::Line(x, y)
                        }
                        PathSeg::Cubic(a, b, c, d, e, f) => {
                            let ((a, b), (c, d), (e, f)) = (map(a, b), map(c, d), map(e, f));
                            PathSeg::Cubic(a, b, c, d, e, f)
                        }
                        PathSeg::Close => PathSeg::Close,
                    })
                    .collect(),
                fill,
                stroke,
                stroke_width: stroke_width * k,
            },
            GraphicItem::Shape { rect, kind, fill, stroke, stroke_width } => {
                let (x, y) = map(rect[0], rect[1]);
                GraphicItem::Shape { rect: [x, y, rect[2] * k, rect[3] * k], kind, fill, stroke, stroke_width: stroke_width * k }
            }
            // Packs hold only paths; anything else stays out.
            _ => continue,
        });
    }
}

fn draw_kind(p: &mut Pen<'_>, kind: &str) {
    match kind {
        "server" => {
            for y in [0.12, 0.40, 0.68] {
                p.round(0.12, y, 0.88, y + 0.22, SKY, BLUE);
                p.circle(0.24, y + 0.11, 0.035, Some(BLUE), BLUE);
                p.line(&[(0.40, y + 0.11), (0.76, y + 0.11)], BLUE);
            }
        }
        "database" => {
            p.rect(0.18, 0.22, 0.82, 0.80, MINT, GREEN);
            for y in [0.80, 0.60, 0.40] {
                p.poly(&[(0.18, y), (0.30, y + 0.06), (0.5, y + 0.08), (0.70, y + 0.06), (0.82, y)], None, Some(GREEN));
            }
            p.poly(
                &[(0.18, 0.22), (0.30, 0.15), (0.5, 0.13), (0.70, 0.15), (0.82, 0.22), (0.70, 0.29), (0.5, 0.31), (0.30, 0.29)],
                Some(MINT),
                Some(GREEN),
            );
        }
        "disk" => {
            p.round(0.14, 0.24, 0.86, 0.76, MIST, SLATE);
            p.circle(0.5, 0.5, 0.16, Some(WHITE), SLATE);
            p.circle(0.5, 0.5, 0.04, Some(SLATE), SLATE);
            p.circle(0.76, 0.66, 0.03, Some(GREEN), GREEN);
        }
        "storage" => {
            p.poly(&[(0.16, 0.22), (0.84, 0.22), (0.74, 0.86), (0.26, 0.86)], Some(SAND), Some(AMBER));
            p.poly(&[(0.14, 0.16), (0.86, 0.16), (0.86, 0.26), (0.14, 0.26)], Some(SAND), Some(AMBER));
            p.line(&[(0.36, 0.46), (0.64, 0.46)], AMBER);
        }
        "internet" => {
            p.circle(0.5, 0.5, 0.36, Some(SKY), BLUE);
            p.line(&[(0.14, 0.5), (0.86, 0.5)], BLUE);
            p.line(&[(0.5, 0.14), (0.5, 0.86)], BLUE);
            p.poly(&[(0.5, 0.14), (0.36, 0.32), (0.32, 0.5), (0.36, 0.68), (0.5, 0.86)], None, Some(BLUE));
            p.poly(&[(0.5, 0.14), (0.64, 0.32), (0.68, 0.5), (0.64, 0.68), (0.5, 0.86)], None, Some(BLUE));
            p.line(&[(0.22, 0.30), (0.78, 0.30)], BLUE);
            p.line(&[(0.22, 0.70), (0.78, 0.70)], BLUE);
        }
        "cloud" => {
            p.circle(0.36, 0.56, 0.18, Some(SKY), BLUE);
            p.circle(0.56, 0.44, 0.22, Some(SKY), BLUE);
            p.circle(0.74, 0.60, 0.14, Some(SKY), BLUE);
            p.rect(0.30, 0.58, 0.76, 0.74, SKY, SKY);
            p.line(&[(0.24, 0.74), (0.80, 0.74)], BLUE);
        }
        "function" => {
            p.round(0.12, 0.12, 0.88, 0.88, SAND, AMBER);
            p.poly(&[(0.30, 0.78), (0.48, 0.24), (0.36, 0.24)], None, Some(AMBER));
            p.poly(&[(0.48, 0.24), (0.70, 0.78)], None, Some(AMBER));
            p.line(&[(0.40, 0.52), (0.58, 0.52)], AMBER);
        }
        "container" => {
            p.rect(0.12, 0.30, 0.88, 0.78, SKY, BLUE);
            for x in [0.28, 0.44, 0.60, 0.76] {
                p.line(&[(x, 0.36), (x, 0.72)], BLUE);
            }
            p.rect(0.30, 0.18, 0.70, 0.30, SKY, BLUE);
        }
        "cluster" => {
            let hex = |cx: f32, cy: f32, r: f32| -> Vec<(f32, f32)> {
                (0..6)
                    .map(|i| {
                        let a = std::f32::consts::FRAC_PI_3 * i as f32;
                        (cx + r * a.cos(), cy + r * a.sin())
                    })
                    .collect()
            };
            p.line(&[(0.32, 0.36), (0.68, 0.36), (0.5, 0.68), (0.32, 0.36)], VIOLET);
            for (cx, cy) in [(0.32, 0.36), (0.68, 0.36), (0.5, 0.68)] {
                p.poly(&hex(cx, cy, 0.16), Some(LILAC), Some(VIOLET));
            }
        }
        "pod" => {
            p.poly(&[(0.5, 0.12), (0.84, 0.30), (0.84, 0.70), (0.5, 0.88), (0.16, 0.70), (0.16, 0.30)], Some(LILAC), Some(VIOLET));
            p.line(&[(0.16, 0.30), (0.5, 0.48), (0.84, 0.30)], VIOLET);
            p.line(&[(0.5, 0.48), (0.5, 0.88)], VIOLET);
        }
        "queue" => {
            p.round(0.08, 0.30, 0.92, 0.70, BLUSH, ROSE);
            for x in [0.20, 0.38, 0.56] {
                p.rect(x, 0.38, x + 0.12, 0.62, WHITE, ROSE);
            }
            p.poly(&[(0.74, 0.40), (0.84, 0.50), (0.74, 0.60)], Some(ROSE), Some(ROSE));
        }
        "balancer" => {
            p.circle(0.5, 0.26, 0.12, Some(MINT), GREEN);
            for x in [0.18, 0.5, 0.82] {
                p.line(&[(0.5, 0.38), (x, 0.66)], GREEN);
                p.rect(x - 0.10, 0.66, x + 0.10, 0.84, MINT, GREEN);
            }
        }
        "cdn" => {
            p.circle(0.5, 0.5, 0.18, Some(SKY), BLUE);
            for (x, y) in [(0.16, 0.18), (0.84, 0.18), (0.16, 0.82), (0.84, 0.82)] {
                p.line(&[(0.5, 0.5), (x, y)], BLUE);
                p.circle(x, y, 0.08, Some(WHITE), BLUE);
            }
        }
        "gateway" => {
            p.round(0.14, 0.14, 0.86, 0.86, LILAC, VIOLET);
            p.line(&[(0.24, 0.5), (0.70, 0.5)], VIOLET);
            p.poly(&[(0.60, 0.38), (0.76, 0.5), (0.60, 0.62)], Some(VIOLET), Some(VIOLET));
            p.line(&[(0.36, 0.26), (0.36, 0.74)], VIOLET);
        }
        "dns" => {
            p.round(0.10, 0.28, 0.90, 0.72, MIST, SLATE);
            p.line(&[(0.22, 0.42), (0.78, 0.42)], SLATE);
            p.line(&[(0.22, 0.58), (0.60, 0.58)], SLATE);
            p.circle(0.74, 0.58, 0.04, Some(SLATE), SLATE);
        }
        "user" => {
            p.circle(0.5, 0.32, 0.16, Some(SKY), INK);
            p.poly(&[(0.18, 0.86), (0.22, 0.62), (0.36, 0.52), (0.64, 0.52), (0.78, 0.62), (0.82, 0.86)], Some(SKY), Some(INK));
        }
        "security" => {
            p.round(0.20, 0.44, 0.80, 0.86, BLUSH, ROSE);
            p.poly(&[(0.32, 0.44), (0.32, 0.30), (0.40, 0.18), (0.60, 0.18), (0.68, 0.30), (0.68, 0.44)], None, Some(ROSE));
            p.circle(0.5, 0.62, 0.06, Some(ROSE), ROSE);
            p.line(&[(0.5, 0.66), (0.5, 0.76)], ROSE);
        }
        "network" => {
            p.circle(0.5, 0.22, 0.10, Some(MIST), SLATE);
            for x in [0.20, 0.5, 0.80] {
                p.line(&[(0.5, 0.32), (0.5, 0.50), (x, 0.50), (x, 0.66)], SLATE);
                p.rect(x - 0.10, 0.66, x + 0.10, 0.82, MIST, SLATE);
            }
        }
        "monitor" => {
            p.round(0.10, 0.16, 0.90, 0.70, MIST, SLATE);
            p.poly(&[(0.18, 0.56), (0.34, 0.44), (0.48, 0.52), (0.64, 0.30), (0.82, 0.40)], None, Some(GREEN));
            p.line(&[(0.5, 0.70), (0.5, 0.84)], SLATE);
            p.line(&[(0.32, 0.84), (0.68, 0.84)], SLATE);
        }
        "cache" => {
            p.round(0.12, 0.22, 0.88, 0.78, BLUSH, ROSE);
            p.poly(&[(0.54, 0.28), (0.36, 0.54), (0.50, 0.54), (0.44, 0.72), (0.64, 0.44), (0.50, 0.44)], Some(ROSE), Some(ROSE));
        }
        "mobile" => {
            p.round(0.30, 0.10, 0.70, 0.90, MIST, INK);
            p.rect(0.36, 0.20, 0.64, 0.74, WHITE, INK);
            p.circle(0.5, 0.82, 0.03, Some(INK), INK);
        }
        "browser" => {
            p.round(0.10, 0.18, 0.90, 0.82, WHITE, INK);
            p.rect(0.10, 0.18, 0.90, 0.30, MIST, INK);
            for x in [0.17, 0.24, 0.31] {
                p.circle(x, 0.24, 0.025, Some(INK), INK);
            }
        }
        _ => {
            // Something WordCraft doesn't draw: a plain box.
            p.round(0.16, 0.16, 0.84, 0.84, MIST, SLATE);
            p.line(&[(0.32, 0.40), (0.68, 0.40)], SLATE);
            p.line(&[(0.32, 0.56), (0.60, 0.56)], SLATE);
        }
    }
}
