//! Checks whether a round cutter reaches everything it is meant to cut.

use crate::geom::{Kind, Part};
use crate::path::{Circle, P2, Path, Seg, dist};

/// Radii and widths may fall short of the cutter by this much (mm).
const SLACK: f64 = 5e-3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// An inside corner without a radius.
    Corner,
    /// An inside radius smaller than the cutter's.
    Radius(f64),
    /// A round hole or pocket of this diameter, smaller than the cutter.
    Hole(f64),
    /// Two walls this far apart, less than the cutter's diameter.
    Narrow(f64),
}

#[derive(Clone, Copy, Debug)]
pub struct Issue {
    pub kind: Kind,
    pub at: P2,
    /// How deep the cutter goes there.
    pub depth: f64,
    pub why: Why,
}

/// A wall the cutter runs along, with the cutter on its left.
struct Wall {
    from: P2,
    seg: Seg,
}

fn minus(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: P2, b: P2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: P2, b: P2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn unit(a: P2) -> P2 {
    let l = a[0].hypot(a[1]).max(1e-12);
    [a[0] / l, a[1] / l]
}

impl Wall {
    /// The direction of travel at a point of the wall.
    fn along(&self, p: P2) -> P2 {
        match self.seg {
            Seg::Line(to) => unit(minus(to, self.from)),
            Seg::Arc { circle, ccw, .. } => {
                let out = unit(minus(p, circle.center));
                if ccw { [-out[1], out[0]] } else { [out[1], -out[0]] }
            }
        }
    }

    /// The direction towards the cutter at a point of the wall.
    fn normal(&self, p: P2) -> P2 {
        let t = self.along(p);
        [-t[1], t[0]]
    }

    /// Whether the arc holds the direction `d` from its center.
    fn spans(&self, d: P2) -> bool {
        let Seg::Arc { circle, ccw, to } = self.seg else { return false };
        let (mut a, mut b) = (minus(self.from, circle.center), minus(to, circle.center));
        if !ccw {
            (a, b) = (b, a);
        }
        // An arc is at most half a turn.
        cross(a, d) >= 0.0 && cross(d, b) >= 0.0
    }

    /// The point of the wall nearest to `p`.
    fn nearest(&self, p: P2) -> P2 {
        let ends = if dist(p, self.from) <= dist(p, self.seg.end()) { self.from } else { self.seg.end() };
        match self.seg {
            Seg::Line(to) => {
                let d = minus(to, self.from);
                let t = (dot(minus(p, self.from), d) / dot(d, d).max(1e-18)).clamp(0.0, 1.0);
                [self.from[0] + t * d[0], self.from[1] + t * d[1]]
            }
            Seg::Arc { circle, .. } => {
                let d = unit(minus(p, circle.center));
                if self.spans(d) { [circle.center[0] + circle.radius * d[0], circle.center[1] + circle.radius * d[1]] } else { ends }
            }
        }
    }

    /// Points along the wall, at most `step` apart, its ends left out.
    fn samples(&self, step: f64) -> Vec<P2> {
        let to = self.seg.end();
        match self.seg {
            Seg::Line(_) => {
                let n = (dist(self.from, to) / step).ceil().clamp(1.0, 2000.0);
                (0..n as u32).map(|i| (f64::from(i) + 0.5) / n).map(|t| [0, 1].map(|k| self.from[k] + t * (to[k] - self.from[k]))).collect()
            }
            Seg::Arc { circle, ccw, .. } => {
                let angle = |p: P2| (p[1] - circle.center[1]).atan2(p[0] - circle.center[0]);
                let turn = (angle(to) - angle(self.from)).rem_euclid(std::f64::consts::TAU);
                let sweep = if ccw { turn } else { turn - std::f64::consts::TAU };
                let n = (sweep.abs() * circle.radius / step).ceil().clamp(1.0, 2000.0);
                (0..n as u32).map(|i| circle.at(angle(self.from) + sweep * (f64::from(i) + 0.5) / n)).collect()
            }
        }
    }
}

/// Whether a closed path runs counter-clockwise.
fn turns_left(path: &Path) -> bool {
    let mut points = vec![path.start];
    let mut from = path.start;
    for &seg in &path.segs {
        points.extend(Wall { from, seg }.samples(f64::INFINITY));
        from = seg.end();
        points.push(from);
    }
    (0..points.len()).map(|i| cross(points[i], points[(i + 1) % points.len()])).sum::<f64>() > 0.0
}

/// The walls of a closed path, turned so that the cutter runs on their left.
fn walls(path: &Path, inside: bool) -> Vec<Wall> {
    let path = if turns_left(path) == inside { path.clone() } else { path.reversed() };
    let mut out: Vec<Wall> = Vec::new();
    let mut from = path.start;
    for seg in path.segs.iter().copied().chain([Seg::Line(path.start)]) {
        if dist(from, seg.end()) > 1e-6 {
            out.push(Wall { from, seg });
        }
        from = seg.end();
    }
    out
}

/// The full circle a path is, if it is one.
fn round(path: &Path) -> Option<Circle> {
    match path.segs[..] {
        [Seg::Arc { circle: a, ccw: c, .. }, Seg::Arc { circle: b, ccw: d, .. }] if path.closed && a == b && c == d => Some(a),
        _ => None,
    }
}

/// Everything in the part's cuts that a cutter of this diameter can't reach. `tolerance` is how
/// closely the paths follow free-form curves.
pub fn check(part: &Part, diameter: f64, tolerance: f64) -> Vec<Issue> {
    let r = diameter / 2.0;
    let mut out: Vec<Issue> = Vec::new();

    // Cuts of a kind share a region: what the cutter runs along, and what may be in its way.
    let mut regions: Vec<(Kind, f64, Vec<Vec<Wall>>)> = Vec::new();
    let mut outside = Vec::new();
    let mut outside_depth = part.thickness;
    for cut in &part.cuts {
        let depth = cut.depth.unwrap_or(part.thickness);
        let mut region = Vec::new();
        for (i, path) in cut.paths.iter().enumerate() {
            let inside = match cut.kind {
                Kind::Exterior => false,
                Kind::Interior => true,
                // The first path of a pocket is its rim, the others are islands.
                Kind::Pocket => i == 0,
                Kind::Online | Kind::Guide => continue,
            };
            match round(path) {
                Some(c) if inside && 2.0 * c.radius < diameter - SLACK => {
                    out.push(Issue { kind: cut.kind, at: c.center, depth, why: Why::Hole(2.0 * c.radius) });
                }
                _ => region.push(walls(path, inside)),
            }
        }
        if cut.kind == Kind::Exterior {
            outside.extend(region);
            outside_depth = depth;
        } else {
            regions.push((cut.kind, depth, region));
        }
    }
    regions.push((Kind::Exterior, outside_depth, outside));

    // A pocket that runs out at the part's edge has no wall there.
    let open = |kind: Kind, p: P2| kind == Kind::Pocket && part.outlines.iter().any(|o| walls(o, true).iter().any(|w| dist(w.nearest(p), p) < 1e-3));

    for (kind, depth, loops) in &regions {
        let (kind, depth) = (*kind, *depth);
        let mut found: Vec<Issue> = Vec::new();
        for walls in loops {
            for (i, w) in walls.iter().enumerate() {
                if let Seg::Arc { circle, ccw: true, .. } = w.seg {
                    let again = found.iter().any(|f| matches!(f.why, Why::Radius(x) if x == circle.radius) && dist(f.at, w.from) < 1e-6 + 2.0 * circle.radius);
                    if circle.radius < r - SLACK && !again {
                        found.push(Issue { kind, at: w.samples(f64::INFINITY)[0], depth, why: Why::Radius(circle.radius) });
                    }
                }
                let next = &walls[(i + 1) % walls.len()];
                let at = w.seg.end();
                let (a, b) = (w.along(at), next.along(at));
                let turn = cross(a, b).atan2(dot(a, b));
                // How far the cutter stays away from the corner.
                let left = r * (1.0 / (turn / 2.0).cos().max(1e-6) - 1.0);
                if turn > 0.0 && left > 2.0 * tolerance + SLACK && !open(kind, at) {
                    found.push(Issue { kind, at, depth, why: Why::Corner });
                }
            }
        }

        // Walls that face each other closer than the cutter is wide.
        let all: Vec<&Wall> = loops.iter().flatten().collect();
        let mut gaps: Vec<(P2, f64, Vec<P2>)> = Vec::new();
        for (i, w) in all.iter().enumerate() {
            for p in w.samples((r / 2.0).max(0.5)) {
                let n = w.normal(p);
                let width = all
                    .iter()
                    .enumerate()
                    .filter(|&(j, o)| j != i && dist(o.from, w.seg.end()) > 1e-6 && dist(o.seg.end(), w.from) > 1e-6)
                    .map(|(_, o)| (o, o.nearest(p)))
                    .filter(|(o, q)| {
                        let d = unit(minus(*q, p));
                        dot(d, n) > 0.9 && dot(o.normal(*q), n) < -0.7
                    })
                    .map(|(_, q)| dist(p, q))
                    .fold(f64::INFINITY, f64::min);
                if width > 1e-3 && width < diameter - SLACK && !open(kind, p) {
                    let middle = [p[0] + n[0] * width / 2.0, p[1] + n[1] * width / 2.0];
                    // The point may join places found apart from each other so far.
                    let mut place = (middle, width, vec![middle]);
                    gaps.retain_mut(|g| {
                        let apart = g.2.iter().all(|q| dist(*q, middle) >= diameter.max(1.5));
                        if !apart {
                            if g.1 <= place.1 {
                                (place.0, place.1) = (g.0, g.1);
                            }
                            place.2.append(&mut g.2);
                        }
                        apart
                    });
                    gaps.push(place);
                }
            }
        }
        found.extend(gaps.into_iter().map(|(at, width, _)| Issue { kind, at, depth, why: Why::Narrow(width) }));
        out.extend(found);
    }
    // Pockets of different depths can share a corner; it is one place.
    let mut once: Vec<Issue> = Vec::new();
    for i in out {
        match once.iter_mut().find(|o| o.kind == i.kind && o.why == i.why && dist(o.at, i.at) < 1e-3) {
            Some(o) => o.depth = o.depth.max(i.depth),
            None => once.push(i),
        }
    }
    once
}

/// The issues in words, alike ones counted together, at most `most` lines.
pub fn describe(issues: &[Issue], diameter: f64, most: usize) -> String {
    let mm = |x: f64| format!("{x:.2}").trim_end_matches('0').trim_end_matches('.').to_string();
    let mut lines: Vec<(String, usize)> = Vec::new();
    for i in issues {
        let place = match i.kind {
            Kind::Exterior => "outline",
            Kind::Interior => "through hole",
            _ => "pocket",
        };
        let line = match i.why {
            Why::Corner => format!("{place}: sharp inside corner, the cutter leaves a radius of {} mm", mm(diameter / 2.0)),
            Why::Radius(r) => format!("{place}: inside radius of {} mm, the cutter needs {} mm", mm(r), mm(diameter / 2.0)),
            Why::Hole(d) => format!("{place}: {} mm across, too small for the cutter", mm(d)),
            Why::Narrow(w) => format!("{place}: only {} mm between the walls", mm(w)),
        };
        match lines.iter_mut().find(|l| l.0 == line) {
            Some(l) => l.1 += 1,
            None => lines.push((line, 1)),
        }
    }
    let rest = lines.len().saturating_sub(most);
    let mut out: Vec<String> = lines.into_iter().take(most).map(|(l, n)| if n > 1 { format!("{n} x {l}") } else { l }).collect();
    if rest > 0 {
        out.push(format!("and {rest} more"));
    }
    out.join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Cut;

    fn closed(points: &[P2]) -> Path {
        Path { closed: true, ..Path::polyline(points) }
    }

    fn rect(w: f64, h: f64) -> Path {
        closed(&[[0.0, 0.0], [w, 0.0], [w, h], [0.0, h], [0.0, 0.0]])
    }

    /// A slot with round ends of this radius, `l` between the centers.
    fn slot(l: f64, radius: f64) -> Path {
        let arc = |x: f64, y: f64| Seg::Arc { circle: Circle { center: [x, 0.0], radius }, ccw: true, to: [x, y] };
        Path { start: [0.0, -radius], segs: vec![Seg::Line([l, -radius]), arc(l, radius), Seg::Line([0.0, radius]), arc(0.0, -radius)], closed: true }
    }

    fn run(kind: Kind, paths: Vec<Path>, diameter: f64) -> Vec<Why> {
        let part = Part { top: 18.0, thickness: 18.0, cuts: vec![Cut { kind, depth: Some(5.0), paths }], outlines: vec![], warnings: vec![] };
        check(&part, diameter, 0.02).into_iter().map(|i| i.why).collect()
    }

    #[test]
    fn a_rectangle_is_sharp_inside_and_fine_outside() {
        for p in [rect(50.0, 30.0), rect(50.0, 30.0).reversed()] {
            assert_eq!(run(Kind::Interior, vec![p.clone()], 6.0), [Why::Corner; 4]);
            assert_eq!(run(Kind::Exterior, vec![p], 6.0), []);
        }
    }

    #[test]
    fn a_radius_passes_up_to_the_cutters() {
        assert_eq!(run(Kind::Pocket, vec![slot(40.0, 3.0)], 6.0), []);
        assert_eq!(run(Kind::Pocket, vec![slot(40.0, 4.0)], 6.0), []);
        let tight = run(Kind::Pocket, vec![slot(40.0, 2.0)], 6.0);
        assert_eq!(tight.iter().filter(|w| **w == Why::Radius(2.0)).count(), 2);
        assert_eq!(tight.iter().filter(|w| matches!(w, Why::Narrow(x) if (x - 4.0).abs() < 1e-6)).count(), 1);
        assert_eq!(tight.len(), 3);
    }

    #[test]
    fn a_hole_must_hold_the_cutter() {
        let hole = |radius| Path::circle(Circle { center: [5.0, 5.0], radius });
        assert_eq!(run(Kind::Interior, vec![hole(2.5)], 6.0), [Why::Hole(5.0)]);
        assert_eq!(run(Kind::Interior, vec![hole(3.0)], 6.0), []);
        assert_eq!(run(Kind::Exterior, vec![hole(2.5)], 6.0), []);
    }

    #[test]
    fn an_island_can_stand_too_close_to_the_rim() {
        let c = |center, radius| Path::circle(Circle { center, radius });
        assert_eq!(run(Kind::Pocket, vec![c([0.0, 0.0], 20.0), c([0.0, 0.0], 10.0)], 6.0), []);
        let tight = run(Kind::Pocket, vec![c([0.0, 0.0], 20.0), c([5.0, 0.0], 10.0)], 6.0);
        assert!(matches!(tight[..], [Why::Narrow(w)] if (w - 5.0).abs() < 0.1), "{tight:?}");
    }

    #[test]
    fn a_notch_in_the_outline_is_checked_from_outside() {
        let p = closed(&[[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [34.0, 40.0], [34.0, 20.0], [30.0, 20.0], [30.0, 40.0], [0.0, 40.0], [0.0, 0.0]]);
        let found = run(Kind::Exterior, vec![p], 6.0);
        assert_eq!(found.iter().filter(|w| **w == Why::Corner).count(), 2);
        assert!(found.iter().any(|w| matches!(w, Why::Narrow(x) if (x - 4.0).abs() < 1e-6)));
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn a_pocket_open_at_the_parts_edge_has_no_corners_there() {
        let part = Part {
            top: 18.0,
            thickness: 18.0,
            cuts: vec![Cut { kind: Kind::Pocket, depth: Some(5.0), paths: vec![rect(50.0, 10.0)] }],
            outlines: vec![rect(50.0, 40.0)],
            warnings: vec![],
        };
        assert_eq!(check(&part, 6.0, 0.02).len(), 0);
    }

    #[test]
    fn a_free_form_curve_is_not_a_row_of_corners() {
        let c = Circle { center: [0.0, 0.0], radius: 8.0 };
        let p: Vec<P2> = (0..=45).map(|i| c.at(f64::from(i % 45) * std::f64::consts::TAU / 45.0)).collect();
        assert_eq!(run(Kind::Interior, vec![closed(&p)], 6.0), []);
    }
}
