//! Writes Shaper Origin's SVG: the cut type is the colour, the depth is `shaper:cutDepth`.

use crate::geom::{Kind, Part};
use crate::path::{P2, Path, Seg};

/// The sides of the custom anchor's triangle: the short one is its X axis, the long one its Y axis.
const ANCHOR: P2 = [5.0, 10.0];

fn num(x: f64) -> String {
    let s = format!("{x:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// The fill, stroke and `shaper:cutType` of a cut.
fn look(kind: Kind) -> (&'static str, &'static str, &'static str) {
    match kind {
        Kind::Exterior => ("#000000", "#000000", "outside"),
        Kind::Interior => ("#FFFFFF", "#000000", "inside"),
        Kind::Pocket => ("#7F7F7F", "none", "pocket"),
        Kind::Online => ("none", "#7F7F7F", "online"),
        Kind::Guide => ("none", "#0068FF", "guide"),
    }
}

fn data(path: &Path, at: &impl Fn(P2) -> P2) -> String {
    let xy = |p: P2| {
        let [x, y] = at(p);
        format!("{} {}", num(x), num(y))
    };
    let mut d = format!("M{}", xy(path.start));
    for s in &path.segs {
        match *s {
            Seg::Line(to) => d.push_str(&format!(" L{}", xy(to))),
            Seg::Arc { circle, ccw, to } => {
                let r = num(circle.radius);
                // SVG's y axis points down, so counter-clockwise is its negative direction.
                d.push_str(&format!(" A{r} {r} 0 0 {} {}", u8::from(!ccw), xy(to)));
            }
        }
    }
    if path.closed {
        d.push_str(" Z");
    }
    d
}

/// The parts side by side, `gap` mm apart, their lower edges in line. `anchor` puts Origin's
/// custom anchor at that place in the whole layout, from [0, 0] (lower left) to [1, 1].
pub fn write(parts: &[(String, Part)], gap: f64, anchor: Option<P2>) -> String {
    let boxes: Vec<(P2, P2)> = parts
        .iter()
        .map(|(_, p)| {
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            p.cuts.iter().flat_map(|c| &c.paths).for_each(|path| path.grow(&mut lo, &mut hi));
            (lo, hi)
        })
        .collect();
    let width = boxes.iter().map(|(lo, hi)| hi[0] - lo[0]).sum::<f64>() + gap * (parts.len() - 1) as f64;
    let height = boxes.iter().map(|(lo, hi)| hi[1] - lo[1]).fold(0.0, f64::max);

    // The page holds the layout and the anchor's triangle, which can stand out of it.
    let mark = anchor.map(|a| [a[0] * width, a[1] * height]);
    let right = mark.map_or(width, |m| width.max(m[0] + ANCHOR[0]));
    let up = mark.map_or(height, |m| height.max(m[1] + ANCHOR[1]));

    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:shaper=\"http://www.shapertools.com/namespaces/shaper\" version=\"1.1\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\n",
        w = num(right),
        h = num(up)
    );
    let mut x = 0.0;
    for ((name, part), (lo, hi)) in parts.iter().zip(&boxes) {
        let at = |p: P2| [p[0] - lo[0] + x, up - (p[1] - lo[1])];
        out.push_str(&format!("  <g>\n    <title>{}, {} mm</title>\n", escape(name), num(part.thickness)));
        for w in &part.warnings {
            out.push_str(&format!("    <desc>{}</desc>\n", escape(w)));
        }
        for cut in &part.cuts {
            let (fill, stroke, kind) = look(cut.kind);
            let d: Vec<String> = cut.paths.iter().map(|p| data(p, &at)).collect();
            let depth = cut.depth.map_or(String::new(), |d| format!(" shaper:cutDepth=\"{}mm\"", num(d)));
            out.push_str(&format!(
                "    <path d=\"{}\" fill=\"{fill}\" fill-rule=\"evenodd\" stroke=\"{stroke}\" stroke-width=\"0.1\" shaper:cutType=\"{kind}\"{depth}/>\n",
                d.join(" ")
            ));
        }
        out.push_str("  </g>\n");
        x += hi[0] - lo[0] + gap;
    }
    if let Some([x, y]) = mark {
        let p = |x: f64, y: f64| format!("{},{}", num(x), num(up - y));
        out.push_str(&format!(
            "  <polygon points=\"{} {} {}\" fill=\"#FF0000\" stroke=\"none\"/>\n",
            p(x, y),
            p(x + ANCHOR[0], y),
            p(x, y + ANCHOR[1])
        ));
    }
    out.push_str("</svg>\n");
    out
}
