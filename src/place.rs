//! Where a body sits in the design. `model.mesh` answers in the coordinates of the body's
//! component, while `model.faces` and picks are in world coordinates.

use serde_json::Value;

use crate::geom::{V3, dot};
use crate::sketch::v3;

/// A rigid placement: the images of the x, y and z axes, then the origin's.
pub type Placement = [V3; 4];

const IDENTITY: Placement = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]];

fn turn(m: &Placement, v: V3) -> V3 {
    [0, 1, 2].map(|k| m[0][k] * v[0] + m[1][k] * v[1] + m[2][k] * v[2])
}

pub fn apply(m: &Placement, p: V3) -> V3 {
    let q = turn(m, p);
    [0, 1, 2].map(|k| q[k] + m[3][k])
}

/// Every place `component` has in the design, from `component.list`.
fn placements(list: &Value, component: u64) -> Vec<Placement> {
    if component == 0 {
        return vec![IDENTITY];
    }
    let nodes = list["components"].as_array();
    let Some(node) = nodes.and_then(|a| a.iter().find(|c| c["id"].as_u64() == Some(component))) else { return vec![] };
    let mut out = Vec::new();
    for o in node["occurrences"].as_array().into_iter().flatten() {
        // The matrix comes by columns, each with a fourth number that is always 0 or 1.
        let column = |i: usize| v3(&Value::Array(o["transform"][i].as_array()?.iter().take(3).cloned().collect()));
        let local = match (column(0), column(1), column(2), column(3)) {
            (Some(x), Some(y), Some(z), Some(t)) => [x, y, z, t],
            _ => IDENTITY,
        };
        for parent in placements(list, o["parent"].as_u64().unwrap_or(0)) {
            out.push([turn(&parent, local[0]), turn(&parent, local[1]), turn(&parent, local[2]), apply(&parent, local[3])]);
        }
    }
    out
}

/// How far the mesh is from the body's own flat and round faces when placed by `m`.
fn misfit(m: &Placement, mesh: &[V3], faces: &[Value]) -> f64 {
    let placed: Vec<V3> = mesh.iter().map(|&p| apply(m, p)).collect();
    let nearest = |f: &dyn Fn(V3) -> f64| placed.iter().map(|&p| f(p).abs()).fold(f64::INFINITY, f64::min);
    faces
        .iter()
        .filter_map(|f| {
            if let (Some(n), Some(at)) = (v3(&f["plane_normal"]), v3(&f["point"])) {
                return Some(nearest(&|p| dot(p, n) - dot(at, n)));
            }
            let c = &f["cylinder"];
            let (o, a, r) = (v3(&c["origin"])?, v3(&c["axis"])?, c["radius"].as_f64()?);
            Some(nearest(&|p| {
                let d = [p[0] - o[0], p[1] - o[1], p[2] - o[2]];
                (dot(d, d) - dot(d, a).powi(2)).max(0.0).sqrt() - r
            }))
        })
        .fold(0.0, f64::max)
}

/// The placement under which the mesh meets the body's faces; a component can have several.
pub fn find(list: &Value, component: u64, mesh: &[V3], faces: &[Value]) -> Option<Placement> {
    placements(list, component)
        .into_iter()
        .map(|m| (misfit(&m, mesh, faces), m))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|(off, _)| *off < 0.01)
        .map(|(_, m)| m)
}
