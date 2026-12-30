//! 2-D paths made of lines and true circular arcs, in mm, x right and y up.

use std::f64::consts::{PI, TAU};

pub type P2 = [f64; 2];

pub fn dist(a: P2, b: P2) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    pub center: P2,
    pub radius: f64,
}

impl Circle {
    fn angle(&self, p: P2) -> f64 {
        (p[1] - self.center[1]).atan2(p[0] - self.center[0])
    }

    pub fn at(&self, angle: f64) -> P2 {
        [self.center[0] + self.radius * angle.cos(), self.center[1] + self.radius * angle.sin()]
    }

    fn residual(&self, p: P2) -> f64 {
        (dist(p, self.center) - self.radius).abs()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Line(P2),
    /// At most half a turn, so the SVG large-arc flag is never needed.
    Arc { circle: Circle, ccw: bool, to: P2 },
}

impl Seg {
    pub fn end(&self) -> P2 {
        match *self {
            Seg::Line(p) | Seg::Arc { to: p, .. } => p,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub start: P2,
    pub segs: Vec<Seg>,
    pub closed: bool,
}

impl Path {
    pub fn end(&self) -> P2 {
        self.segs.last().map_or(self.start, Seg::end)
    }

    pub fn circle(c: Circle) -> Path {
        let (a, b) = (c.at(0.0), c.at(PI));
        let arc = |to| Seg::Arc { circle: c, ccw: true, to };
        Path { start: a, segs: vec![arc(b), arc(a)], closed: true }
    }

    /// An open arc running `sweep` radians (positive: counter-clockwise) from angle `from`.
    pub fn arc(c: Circle, from: f64, sweep: f64) -> Path {
        let start = c.at(from);
        let mut segs = Vec::new();
        push_arc(&mut segs, c, from, sweep, c.at(from + sweep));
        Path { start, segs, closed: false }
    }

    pub fn polyline(points: &[P2]) -> Path {
        Path { start: points[0], segs: points[1..].iter().map(|&p| Seg::Line(p)).collect(), closed: false }
    }

    pub fn reversed(&self) -> Path {
        let mut starts = vec![self.start];
        starts.extend(self.segs.iter().map(Seg::end));
        let segs = (0..self.segs.len())
            .rev()
            .map(|i| match self.segs[i] {
                Seg::Line(_) => Seg::Line(starts[i]),
                Seg::Arc { circle, ccw, .. } => Seg::Arc { circle, ccw: !ccw, to: starts[i] },
            })
            .collect();
        Path { start: self.end(), segs, closed: self.closed }
    }

    /// Grows `lo`/`hi` to hold the path, the bulge of its arcs included.
    pub fn grow(&self, lo: &mut P2, hi: &mut P2) {
        let mut add = |p: P2| {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        };
        add(self.start);
        let mut from = self.start;
        for s in &self.segs {
            if let Seg::Arc { circle, ccw, to } = *s {
                let (a, b) = if ccw { (circle.angle(from), circle.angle(to)) } else { (circle.angle(to), circle.angle(from)) };
                let sweep = (b - a).rem_euclid(TAU);
                for quarter in 0..4 {
                    let q = f64::from(quarter) * PI / 2.0;
                    if (q - a).rem_euclid(TAU) < sweep {
                        add(circle.at(q));
                    }
                }
            }
            from = s.end();
            add(from);
        }
    }
}

fn push_arc(segs: &mut Vec<Seg>, circle: Circle, from: f64, sweep: f64, to: P2) {
    let ccw = sweep > 0.0;
    let parts = if sweep.abs() > PI - 1e-6 { 2 } else { 1 };
    for i in 1..parts {
        segs.push(Seg::Arc { circle, ccw, to: circle.at(from + sweep * f64::from(i) / f64::from(parts)) });
    }
    segs.push(Seg::Arc { circle, ccw, to });
}

/// The signed turn from `a` to `b` around the circle, in (-PI, PI].
fn turn(c: &Circle, a: P2, b: P2) -> f64 {
    let d = (c.angle(b) - c.angle(a)).rem_euclid(TAU);
    if d > PI { d - TAU } else { d }
}

/// The circle the chord `a`-`b` approximates, if any: both ends lie on it and the chord stays
/// within the mesh tolerance of it. A real flat across a round hole fails the second test.
fn circle_of(circles: &[Circle], a: P2, b: P2, tol: f64) -> Option<usize> {
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    circles
        .iter()
        .enumerate()
        .map(|(i, c)| (i, c.residual(a).max(c.residual(b)), c.residual(mid)))
        .filter(|&(_, ends, mid)| ends <= tol && mid <= 2.0 * tol)
        .min_by(|x, y| x.1.total_cmp(&y.1))
        .map(|(i, ..)| i)
}

/// Turns a closed polygon back into lines and exact arcs of the part's own cylinders.
pub fn fit(points: &[P2], circles: &[Circle], tol: f64) -> Path {
    let n = points.len();
    let label: Vec<Option<(usize, bool)>> = (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            circle_of(circles, a, b, tol).map(|c| (c, turn(&circles[c], a, b) > 0.0))
        })
        .collect();
    let Some(first) = (0..n).find(|&i| label[i] != label[(i + n - 1) % n]) else {
        if let Some((c, _)) = label[0] {
            return Path::circle(circles[c]);
        }
        return lines(points);
    };

    let at = |i: usize| points[(first + i) % n];
    let start = at(0);
    let mut segs = Vec::new();
    let mut i = 0;
    while i < n {
        let l = label[(first + i) % n];
        let mut j = i + 1;
        while j < n && label[(first + j) % n] == l {
            j += 1;
        }
        match l {
            // A single chord is within the tolerance as it is, and may be a real straight edge.
            Some((c, _)) if j - i > 1 => {
                let circle = circles[c];
                let sweep = (i..j).map(|k| turn(&circle, at(k), at(k + 1))).sum();
                push_arc(&mut segs, circle, circle.angle(at(i)), sweep, at(j));
            }
            _ => segs.extend((i..j).map(|k| Seg::Line(at(k + 1)))),
        }
        i = j;
    }
    Path { start, segs: merge_lines(start, segs), closed: true }
}

fn lines(points: &[P2]) -> Path {
    // Start at a corner, so the seam does not leave a point in the middle of a straight edge.
    let n = points.len();
    let first = (0..n).find(|&i| !straight(points[(i + n - 1) % n], points[i], points[(i + 1) % n])).unwrap_or(0);
    let start = points[first];
    let segs = (1..=n).map(|k| Seg::Line(points[(first + k) % n])).collect();
    Path { start, segs: merge_lines(start, segs), closed: true }
}

/// Whether `b` lies on the straight way from `a` to `c`.
fn straight(a: P2, b: P2, c: P2) -> bool {
    let (d, e) = ([c[0] - a[0], c[1] - a[1]], [b[0] - a[0], b[1] - a[1]]);
    let l = d[0].hypot(d[1]);
    let along = e[0] * d[0] + e[1] * d[1];
    l > 0.0 && (d[0] * e[1] - d[1] * e[0]).abs() <= 2e-5 * l && along >= 0.0 && along <= l * l
}

fn merge_lines(start: P2, segs: Vec<Seg>) -> Vec<Seg> {
    let mut out: Vec<Seg> = Vec::with_capacity(segs.len());
    for s in segs {
        if let (Seg::Line(to), Some(&Seg::Line(corner))) = (s, out.last()) {
            let from = if out.len() > 1 { out[out.len() - 2].end() } else { start };
            if straight(from, corner, to) {
                out.pop();
            }
        }
        out.push(s);
    }
    out
}

/// Joins paths that share an end point, so the router follows them without lifting.
pub fn chain(mut paths: Vec<Path>) -> Vec<Path> {
    const JOIN: f64 = 1e-4;
    let mut out = Vec::new();
    while !paths.is_empty() {
        let mut run = paths.remove(0);
        while !run.closed {
            if dist(run.start, run.end()) <= JOIN && run.segs.len() > 1 {
                run.closed = true;
                break;
            }
            let touches = |p: &Path, end: P2| !p.closed && (dist(p.start, end) <= JOIN || dist(p.end(), end) <= JOIN);
            let next = if let Some(i) = paths.iter().position(|p| touches(p, run.end())) {
                i
            } else if let Some(i) = paths.iter().position(|p| touches(p, run.start)) {
                run = run.reversed();
                i
            } else {
                break;
            };
            let p = paths.remove(next);
            let p = if dist(p.start, run.end()) <= JOIN { p } else { p.reversed() };
            run.segs.extend(p.segs);
        }
        out.push(run);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arcs(p: &Path) -> usize {
        p.segs.iter().filter(|s| matches!(s, Seg::Arc { .. })).count()
    }

    #[test]
    fn a_tessellated_circle_becomes_a_circle() {
        let c = Circle { center: [3.0, 4.0], radius: 10.0 };
        let pts: Vec<P2> = (0..64).map(|i| c.at(f64::from(i) * TAU / 64.0)).collect();
        assert_eq!(fit(&pts, &[c], 0.02), Path::circle(c));
    }

    #[test]
    fn a_rounded_rectangle_keeps_four_lines_and_four_arcs() {
        let centers = [[90.0, 50.0], [10.0, 50.0], [10.0, 10.0], [90.0, 10.0]];
        let circles = centers.map(|center| Circle { center, radius: 10.0 });
        let mut pts = Vec::new();
        for (q, c) in circles.iter().enumerate() {
            pts.extend((0..=16).map(|i| c.at((q as f64 + f64::from(i) / 16.0) * PI / 2.0)));
        }
        let p = fit(&pts, &circles, 0.02);
        assert_eq!((p.segs.len(), arcs(&p)), (8, 4));
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        p.grow(&mut lo, &mut hi);
        assert!(dist(lo, [0.0, 0.0]) < 1e-9 && dist(hi, [100.0, 60.0]) < 1e-9);
    }

    #[test]
    fn a_flat_across_a_round_hole_stays_straight() {
        let c = Circle { center: [0.0, 0.0], radius: 10.0 };
        let pts: Vec<P2> = (0..=48).map(|i| c.at(f64::from(i) * 1.5 * PI / 48.0)).collect();
        let p = fit(&pts, &[c], 0.02);
        // Three quarters of a turn is written as two arcs, then the chord closes it.
        assert_eq!((p.segs.len(), arcs(&p)), (3, 2));
    }

    #[test]
    fn a_reversed_path_covers_the_same_box() {
        let p = Path::arc(Circle { center: [0.0, 0.0], radius: 5.0 }, 0.3, 4.0);
        let bounds = |p: &Path| {
            let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
            p.grow(&mut lo, &mut hi);
            (lo, hi)
        };
        let (a, b) = (bounds(&p), bounds(&p.reversed()));
        assert!(dist(a.0, b.0) < 1e-9 && dist(a.1, b.1) < 1e-9);
        assert!((a.0[0] + 5.0).abs() < 1e-9);
    }

    #[test]
    fn touching_curves_are_chained_and_closed() {
        let l = |a, b| Path::polyline(&[a, b]);
        let out = chain(vec![l([0.0, 0.0], [1.0, 0.0]), l([0.0, 1.0], [0.0, 0.0]), l([0.0, 1.0], [1.0, 0.0]), l([5.0, 5.0], [6.0, 5.0])]);
        assert_eq!(out.len(), 2);
        assert!(out[0].closed && out[0].segs.len() == 3 && !out[1].closed);
    }
}
