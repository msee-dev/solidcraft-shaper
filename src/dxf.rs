//! Writes DXF for Estlcam: plain lines, arcs and circles, with cut type, tool and depth in the
//! layer name (`Teil_1_18.00`), from which Estlcam 12 can create its objects.

use crate::geom::{Kind, Part};
use crate::path::{Circle, P2, Path, Seg, dist};

/// What the layers are called. Estlcam reads the words in the language it runs in.
pub struct Layers {
    pub part: String,
    pub hole: String,
    pub pocket: String,
    pub engraving: String,
    pub guide: String,
    /// The number of the tool in Estlcam's tool list.
    pub tool: u64,
}

impl Layers {
    fn name(&self, kind: Kind, depth: Option<f64>) -> String {
        let word = match kind {
            Kind::Exterior => &self.part,
            Kind::Interior => &self.hole,
            Kind::Pocket => &self.pocket,
            Kind::Online => &self.engraving,
            Kind::Guide => &self.guide,
        };
        depth.map_or_else(|| word.clone(), |d| format!("{word}_{}_{d:.2}", self.tool))
    }
}

/// AutoCAD colour numbers, only to tell the cut types apart on screen.
fn color(kind: Kind) -> u8 {
    match kind {
        Kind::Exterior => 7,
        Kind::Interior => 1,
        Kind::Pocket => 3,
        Kind::Online => 6,
        Kind::Guide => 5,
    }
}

struct Tags(String);

impl Tags {
    fn text(&mut self, code: u16, value: &str) {
        self.0.push_str(&format!("{code}\n{value}\n"));
    }

    fn number(&mut self, code: u16, value: f64) {
        // Adding 0 turns -0 into 0.
        self.text(code, &format!("{:.6}", (value * 1e6).round() / 1e6 + 0.0));
    }

    fn point(&mut self, code: u16, p: P2) {
        self.number(code, p[0]);
        self.number(code + 10, p[1]);
        self.number(code + 20, 0.0);
    }
}

/// The circle a path runs once around, if that is all it does.
fn full_circle(path: &Path) -> Option<Circle> {
    match path.segs[..] {
        [Seg::Arc { circle: a, ccw: c, .. }, Seg::Arc { circle: b, ccw: d, .. }] if path.closed && a == b && c == d => Some(a),
        _ => None,
    }
}

fn entities(out: &mut Tags, path: &Path, layer: &str, at: &impl Fn(P2) -> P2) {
    if let Some(c) = full_circle(path) {
        out.text(0, "CIRCLE");
        out.text(8, layer);
        out.point(10, at(c.center));
        out.number(40, c.radius);
        return;
    }
    let line = |out: &mut Tags, a: P2, b: P2| {
        // What rounds to a point is no line.
        if dist(a, b) > 1e-5 {
            out.text(0, "LINE");
            out.text(8, layer);
            out.point(10, at(a));
            out.point(11, at(b));
        }
    };
    let mut from = path.start;
    for s in &path.segs {
        match *s {
            Seg::Line(to) => line(out, from, to),
            Seg::Arc { circle, ccw, to } => {
                let angle = |p: P2| (p[1] - circle.center[1]).atan2(p[0] - circle.center[0]).to_degrees().rem_euclid(360.0);
                // DXF arcs always run counter-clockwise.
                let (a, b) = if ccw { (from, to) } else { (to, from) };
                out.text(0, "ARC");
                out.text(8, layer);
                out.point(10, at(circle.center));
                out.number(40, circle.radius);
                out.number(50, angle(a));
                out.number(51, angle(b));
            }
        }
        from = s.end();
    }
    if path.closed {
        line(out, from, path.start);
    }
}

/// The parts side by side, `gap` mm apart, with the lower left corner of it all at the zero point.
pub fn write(parts: &[(String, Part)], gap: f64, layers: &Layers) -> String {
    let mut names: Vec<(String, u8)> = Vec::new();
    let mut body = Tags(String::new());
    let mut x = 0.0;
    for (_, part) in parts {
        let (lo, hi) = part.bounds();
        let at = |p: P2| [p[0] - lo[0] + x, p[1] - lo[1]];
        for cut in &part.cuts {
            let layer = layers.name(cut.kind, cut.depth);
            cut.paths.iter().for_each(|p| entities(&mut body, p, &layer, &at));
            if !names.iter().any(|n| n.0 == layer) {
                names.push((layer, color(cut.kind)));
            }
        }
        x += hi[0] - lo[0] + gap;
    }

    let mut out = Tags(String::new());
    for (code, value) in [
        (0, "SECTION"), (2, "HEADER"), (9, "$ACADVER"), (1, "AC1009"), (9, "$INSUNITS"), (70, "4"), (0, "ENDSEC"),
        (0, "SECTION"), (2, "TABLES"), (0, "TABLE"), (2, "LTYPE"), (70, "1"),
        (0, "LTYPE"), (2, "CONTINUOUS"), (70, "0"), (3, "Solid line"), (72, "65"), (73, "0"), (40, "0.0"), (0, "ENDTAB"),
        (0, "TABLE"), (2, "LAYER"),
    ] {
        out.text(code, value);
    }
    out.text(70, &names.len().to_string());
    for (name, color) in &names {
        out.text(0, "LAYER");
        out.text(2, name);
        out.text(70, "0");
        out.text(62, &color.to_string());
        out.text(6, "CONTINUOUS");
    }
    for (code, value) in [(0, "ENDTAB"), (0, "ENDSEC"), (0, "SECTION"), (2, "ENTITIES")] {
        out.text(code, value);
    }
    out.0.push_str(&body.0);
    out.text(0, "ENDSEC");
    out.text(0, "EOF");
    out.0
}
