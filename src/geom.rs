//! From a body's triangle mesh and exact cylinders to the cuts that make it from flat stock.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;

use crate::path::{Circle, P2, Path, dist, fit};

pub type V3 = [f64; 3];
type Loop = Vec<P2>;
/// Shapes of an outer loop followed by its holes.
type Region = Vec<Vec<Loop>>;

/// Heights closer than this (mm) are one level.
pub const LEVEL: f64 = 1e-3;
/// Two unit vectors with a dot product above this are parallel (about 0.08 degrees).
pub const PARALLEL: f64 = 1.0 - 1e-6;
/// Faces closer to the vertical than this are walls.
const SLOPE: f64 = 1e-4;

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn normalize(a: V3) -> Option<V3> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-12).then(|| a.map(|c| c / l))
}

/// The view from the router onto the part: `x` right, `y` up, `n` towards the router.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: V3,
    pub y: V3,
    pub n: V3,
}

impl Frame {
    pub fn new(n: V3) -> Frame {
        let a = if n[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
        let d = dot(a, n);
        let x = normalize([a[0] - d * n[0], a[1] - d * n[1], a[2] - d * n[2]]).unwrap_or([1.0, 0.0, 0.0]);
        Frame { x, y: cross(n, x), n }
    }

    pub fn flat(&self, p: V3) -> P2 {
        [dot(p, self.x), dot(p, self.y)]
    }

    /// The point of the world at `p`, this far along `n`.
    pub fn lift(&self, p: P2, height: f64) -> V3 {
        [0, 1, 2].map(|k| p[0] * self.x[k] + p[1] * self.y[k] + height * self.n[k])
    }
}

pub struct Cylinder {
    pub origin: V3,
    pub axis: V3,
    pub radius: f64,
}

/// A body in world coordinates.
pub struct Solid {
    pub positions: Vec<V3>,
    pub triangles: Vec<[u32; 3]>,
    pub cylinders: Vec<Cylinder>,
    /// The chord tolerance the mesh was made with, in mm.
    pub tolerance: f64,
}

struct Tri {
    idx: [u32; 3],
    normal: V3,
    area: f64,
    height: f64,
}

impl Solid {
    fn tris(&self, n: V3) -> Vec<Tri> {
        self.triangles
            .iter()
            .filter_map(|t| {
                let [a, b, c] = t.map(|i| self.positions[i as usize]);
                let normal = cross(sub(b, a), sub(c, a));
                let area = dot(normal, normal).sqrt() / 2.0;
                let height = (dot(a, n) + dot(b, n) + dot(c, n)) / 3.0;
                Some(Tri { idx: *t, normal: normalize(normal)?, area, height })
            })
            .collect()
    }

    /// The direction to cut from: the axis with the largest flat area, from the side with more
    /// pocket floors, else the one with less area left at the top. On a tie the side facing up wins.
    pub fn auto_direction(&self) -> Option<V3> {
        let tris = self.tris([0.0; 3]);
        let mut areas: Vec<(V3, f64)> = Vec::new();
        for t in &tris {
            match areas.iter_mut().find(|(n, _)| dot(*n, t.normal).abs() > PARALLEL) {
                Some(a) => a.1 += t.area,
                None => areas.push((t.normal, t.area)),
            }
        }
        let axis = areas.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?.0;
        let flip = axis.map(|c| -c);
        let look = |n: V3| {
            let tris = self.tris(n);
            let flats = levels(&tris, n);
            let (top, left) = flats.last().map_or((0.0, 0.0), |(h, t)| (*h, t.iter().map(|t| t.area).sum::<f64>()));
            (flats.len() + self.slopes(&tris, n, top).0.len(), left)
        };
        let up = [axis[2], axis[1], axis[0]].into_iter().find(|c| c.abs() > 1e-6).is_some_and(|c| c > 0.0);
        let (a, b) = (look(axis), look(flip));
        let first = match a.0.cmp(&b.0) {
            Ordering::Equal if (a.1 - b.1).abs() > 1e-3 => a.1 < b.1,
            Ordering::Equal => up,
            more => more == Ordering::Greater,
        };
        Some(if first { axis } else { flip })
    }

    /// The sloped areas facing `n`, which are no flat cuts, except the drill point of a blind hole:
    /// a dish with a level rim below `top` is a pocket down to that rim. Returns the dishes with
    /// the height of their rims, and how many other sloped areas there are.
    fn slopes<'a>(&self, tris: &'a [Tri], n: V3, top: f64) -> (Vec<(f64, Vec<&'a Tri>)>, usize) {
        let sloped: Vec<&Tri> = tris.iter().filter(|t| (SLOPE..=PARALLEL).contains(&dot(t.normal, n))).collect();
        let (mut dishes, mut others) = (Vec::new(), 0);
        for patch in connected(&sloped) {
            let edge = rings(&patch);
            let rim: Vec<f64> = edge.iter().flatten().map(|&i| dot(self.positions[i as usize], n)).collect();
            let level = rim.iter().copied().fold(f64::INFINITY, f64::min);
            let lowest = patch.iter().map(|t| t.height).fold(f64::INFINITY, f64::min);
            if edge.len() == 1 && lowest < level && level < top - LEVEL && rim.iter().all(|h| h - level <= LEVEL) {
                dishes.push((level, patch));
            } else {
                others += 1;
            }
        }
        (dishes, others)
    }

    /// The boundary of a set of triangles, seen along the frame. Edges two of them share cancel.
    fn boundary(&self, tris: &[&Tri], frame: &Frame) -> Vec<Loop> {
        rings(tris).into_iter().map(|r| r.iter().map(|&i| snap(frame.flat(self.positions[i as usize]))).collect()).collect()
    }
}

/// Faces that meet can differ in the last bits of a coordinate. On a 10 nm grid they agree.
fn snap(p: P2) -> P2 {
    p.map(|c| (c * 1e5).round() / 1e5)
}

/// The closed vertex rings around a set of triangles.
fn rings(tris: &[&Tri]) -> Vec<Vec<u32>> {
    let mut edges: BTreeMap<(u32, u32), i32> = BTreeMap::new();
    for t in tris {
        let [a, b, c] = t.idx;
        for (p, q) in [(a, b), (b, c), (c, a)] {
            if p < q {
                *edges.entry((p, q)).or_default() += 1;
            } else {
                *edges.entry((q, p)).or_default() -= 1;
            }
        }
    }
    let mut next: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for ((p, q), count) in edges {
        let (from, to) = if count > 0 { (p, q) } else { (q, p) };
        for _ in 0..count.abs() {
            next.entry(from).or_default().push(to);
        }
    }
    let mut out = Vec::new();
    while let Some(start) = next.iter().find(|(_, v)| !v.is_empty()).map(|(&k, _)| k) {
        let mut ring = Vec::new();
        let mut at = start;
        while let Some(to) = next.get_mut(&at).and_then(Vec::pop) {
            ring.push(at);
            at = to;
            if at == start {
                break;
            }
        }
        if ring.len() > 2 {
            out.push(ring);
        }
    }
    out
}

/// The heights of the flat areas facing `n`, lowest first, with their triangles.
fn levels(tris: &[Tri], n: V3) -> Vec<(f64, Vec<&Tri>)> {
    let mut flat: Vec<&Tri> = tris.iter().filter(|t| dot(t.normal, n) > PARALLEL).collect();
    flat.sort_by(|a, b| a.height.total_cmp(&b.height));
    let mut out: Vec<(f64, Vec<&Tri>)> = Vec::new();
    for t in flat {
        match out.last_mut() {
            Some((h, members)) if t.height - *h <= LEVEL => members.push(t),
            _ => out.push((t.height, vec![t])),
        }
    }
    out
}

/// Groups triangles that share an edge.
fn connected<'a>(tris: &[&'a Tri]) -> Vec<Vec<&'a Tri>> {
    let mut group: Vec<usize> = (0..tris.len()).collect();
    fn root(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    let mut seen: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for (i, t) in tris.iter().enumerate() {
        let [a, b, c] = t.idx;
        for (p, q) in [(a, b), (b, c), (c, a)] {
            let j = *seen.entry((p.min(q), p.max(q))).or_insert(i);
            let (x, y) = (root(&mut group, i), root(&mut group, j));
            group[x] = y;
        }
    }
    let mut out: BTreeMap<usize, Vec<&Tri>> = BTreeMap::new();
    for (i, t) in tris.iter().enumerate() {
        out.entry(root(&mut group, i)).or_default().push(t);
    }
    out.into_values().collect()
}

fn area(l: &Loop) -> f64 {
    let n = l.len();
    (0..n).map(|i| l[i][0] * l[(i + 1) % n][1] - l[(i + 1) % n][0] * l[i][1]).sum::<f64>() / 2.0
}

/// Whether a loop is only a gap between two tessellations of one curve, not a real shape.
fn sliver(l: &Loop, tol: f64) -> bool {
    let n = l.len();
    let around: f64 = (0..n).map(|i| dist(l[i], l[(i + 1) % n])).sum();
    n < 3 || area(l).abs() <= 0.5 * around * tol.min(0.05)
}

fn union(loops: Vec<Loop>, tol: f64) -> Region {
    let shapes: Region = loops.simplify_shape(FillRule::NonZero);
    shapes
        .into_iter()
        .filter(|s| !sliver(&s[0], tol))
        .map(|s| s.into_iter().enumerate().filter(|(i, l)| *i == 0 || !sliver(l, tol)).map(|(_, l)| l).collect())
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Exterior,
    Pocket,
    Interior,
    Online,
    Guide,
}

#[derive(Clone, Debug)]
pub struct Cut {
    pub kind: Kind,
    /// Below the top of the stock, in mm. A guide has none.
    pub depth: Option<f64>,
    pub paths: Vec<Path>,
}

#[derive(Debug)]
pub struct Part {
    /// The height depths are measured from, along the frame's `n`.
    pub top: f64,
    pub thickness: f64,
    pub cuts: Vec<Cut>,
    /// The part's edge, however it is cut.
    pub outlines: Vec<Path>,
    pub warnings: Vec<String>,
}

/// One flat face, told by a point on it.
pub struct Face {
    pub at: P2,
    pub area: f64,
}

pub struct Options {
    /// Export this face, at the height `top`, instead of the whole part.
    pub face: Option<Face>,
    /// How the outline is cut: normally from outside.
    pub outline: Kind,
    /// The depth of the outline and the through holes. Default: through the part.
    pub outline_depth: Option<f64>,
    /// The height of the stock's top along the cutting direction. Default: the highest flat face.
    pub top: Option<f64>,
    pub pockets: bool,
    /// Cut each pocket through the deeper pockets and holes it opens into.
    pub extend: bool,
    /// Added to the depth of cuts that go through the part.
    pub through_extra: f64,
}

struct Floor {
    height: f64,
    loops: Vec<Loop>,
}

/// The cuts that make `solid`, cutting against `frame.n`.
pub fn part(solid: &Solid, frame: &Frame, o: &Options) -> Result<Part, String> {
    let (n, tol) = (frame.n, solid.tolerance);
    let tris = solid.tris(n);
    let flats = levels(&tris, n);
    let highest = flats.last().ok_or("no flat face points towards the router")?.0;
    let top = o.top.unwrap_or(highest);
    let heights = || solid.positions.iter().map(|&p| dot(p, n));
    let bottom = heights().fold(f64::INFINITY, f64::min);
    let thickness = top - bottom;
    if thickness <= LEVEL {
        return Err("the part has no thickness below the chosen face".into());
    }

    let mut warnings = Vec::new();
    if o.face.is_none() && heights().fold(f64::NEG_INFINITY, f64::max) > top + LEVEL {
        warnings.push("the part stands above the chosen face; what is above it is not cut".to_string());
    }
    if tris.iter().any(|t| dot(t.normal, n) < -SLOPE && t.height > bottom + LEVEL) {
        warnings.push("features on the underside can't be cut from this side; export the other side too".into());
    }

    let mut floors: Vec<Floor> = flats
        .iter()
        .filter(|(h, _)| *h < top - LEVEL)
        .map(|(h, t)| Floor { height: *h, loops: solid.boundary(t, frame) })
        .collect();

    let (dishes, skipped) = solid.slopes(&tris, n, top);
    floors.extend(dishes.iter().map(|(h, t)| Floor { height: *h, loops: solid.boundary(t, frame) }));
    let dishes = dishes.len();
    if dishes > 0 {
        warnings.push(format!("{dishes} pointed or round hole bottom(s) are cut flat, down to where the hole's wall ends"));
    }
    if skipped > 0 {
        warnings.push(format!("{skipped} sloped or curved surface(s), such as chamfers and fillets, are not flat cuts and are left out"));
    }

    let mut circles: Vec<Circle> = Vec::new();
    for c in solid.cylinders.iter().filter(|c| dot(c.axis, n).abs() > PARALLEL) {
        let c = Circle { center: frame.flat(c.origin), radius: c.radius };
        if !circles.iter().any(|d| dist(c.center, d.center) < 1e-5 && (c.radius - d.radius).abs() < 1e-5) {
            circles.push(c);
        }
    }
    let path = |l: &Loop| fit(l, &circles, tol);

    // Everything seen from above, whatever its height, is the part. What shows through is a hole.
    let facing: Vec<&Tri> = tris.iter().filter(|t| dot(t.normal, n) >= SLOPE).collect();
    let silhouette = union(solid.boundary(&facing, frame), tol);
    let through = Some(o.outline_depth.unwrap_or(thickness + o.through_extra));
    let mut holes: Vec<Loop> = silhouette.iter().flat_map(|s| s[1..].iter().cloned().map(filled)).collect();
    let mut outlines: Vec<Loop> = silhouette.into_iter().map(|mut s| s.swap_remove(0)).collect();
    let mut raised: Vec<Loop> = Vec::new();
    if let Some(face) = &o.face {
        let level = flats.iter().find(|(h, _)| (h - top).abs() <= LEVEL).ok_or("the picked face is no longer there")?;
        let shape = connected(&level.1)
            .into_iter()
            .find(|patch| patch.iter().any(|t| holds(&t.idx.map(|i| frame.flat(solid.positions[i as usize])), face.at)))
            .ok_or("the picked face is no longer there")?;
        let size: f64 = shape.iter().map(|t| t.area).sum();
        if (size - face.area).abs() > 0.02 * size {
            warnings.push("the picked face is exported together with the faces that continue it in the same plane".into());
        }
        let mut shape = union(solid.boundary(&shape, frame), tol);
        // What rises from the face is no pocket: it leaves an opening in the face.
        let above: Vec<&Tri> = facing.iter().copied().filter(|t| t.height > top + LEVEL).collect();
        let above = union(solid.boundary(&above, frame), tol);
        raised = shape.iter().flat_map(|s| s[1..].iter().cloned().map(filled)).filter(|l| overlaps(&vec![l.clone()], &above)).collect();
        if !raised.is_empty() {
            warnings.push(format!("{} raised area(s) on the picked face are cut out of it", raised.len()));
        }
        outlines = shape.iter_mut().map(|s| s.swap_remove(0)).collect();
        holes = within(vec![holes], &outlines, tol).into_iter().map(|mut s| s.swap_remove(0)).collect();
    }
    let mut cuts: Vec<Cut> = outlines.iter().map(|l| Cut { kind: o.outline, depth: through, paths: vec![path(l)] }).collect();
    let edge = cuts.iter().flat_map(|c| c.paths.clone()).collect();
    if cuts.is_empty() {
        return Err("no closed outline was found".into());
    }

    if o.pockets {
        // Shallow to deep, so the deeper cut shows on top of the shallower one it lies in.
        floors.sort_by(|a, b| b.height.total_cmp(&a.height));
        for (i, floor) in floors.iter().enumerate() {
            let own = union(floor.loops.clone(), tol);
            let region = if o.extend {
                let below = floors[i..].iter().flat_map(|f| f.loops.iter().cloned());
                union(below.chain(holes.iter().cloned()).collect(), tol).into_iter().filter(|s| overlaps(s, &own)).collect()
            } else {
                own
            };
            let region = if o.face.is_some() { within(region, &outlines, tol) } else { region };
            cuts.extend(region.iter().map(|s| Cut {
                kind: Kind::Pocket,
                depth: Some(top - floor.height),
                paths: s.iter().map(path).collect(),
            }));
        }
    }
    cuts.extend(holes.iter().chain(&raised).map(|l| Cut { kind: Kind::Interior, depth: through, paths: vec![path(l)] }));
    Ok(Part { top, thickness, cuts, outlines: edge, warnings })
}

fn overlaps(shape: &Vec<Loop>, own: &Region) -> bool {
    let common: Region = shape.overlay(own, OverlayRule::Intersect, FillRule::NonZero);
    common.iter().map(|s| s.iter().map(area).sum::<f64>().abs()).sum::<f64>() > 1e-3
}

/// The loop running counter-clockwise, so that a hole's loop fills the hole.
fn filled(mut l: Loop) -> Loop {
    if area(&l) < 0.0 {
        l.reverse();
    }
    l
}

/// The part of `region` inside the outlines.
fn within(region: Region, outlines: &[Loop], tol: f64) -> Region {
    let outlines: Region = outlines.iter().map(|l| vec![l.clone()]).collect();
    region
        .into_iter()
        .flat_map(|s| -> Region { s.overlay(&outlines, OverlayRule::Intersect, FillRule::NonZero) })
        .filter(|s| !sliver(&s[0], tol))
        .collect()
}

/// Whether the counter-clockwise triangle holds the point, its edge included.
fn holds(t: &[P2; 3], p: P2) -> bool {
    (0..3).all(|i| {
        let (a, b) = (t[i], t[(i + 1) % 3]);
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) >= -1e-4 * dist(a, b)
    })
}
