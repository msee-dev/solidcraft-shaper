//! Sketch curves, as `sketch.inspect` lists them, to paths in the router's view.

use std::f64::consts::TAU;

use serde_json::Value;

use crate::geom::{Frame, PARALLEL, V3, cross, dot};
use crate::path::{Circle, P2, Path, dist};

fn numbers<const N: usize>(v: &Value) -> Option<[f64; N]> {
    v.as_array()?.iter().map(Value::as_f64).collect::<Option<Vec<_>>>()?.try_into().ok()
}

pub fn v3(v: &Value) -> Option<V3> {
    numbers(v)
}

/// The curves of `sketch` that `wanted` accepts by id, without its construction lines.
pub fn paths(sketch: &Value, frame: &Frame, tol: f64, wanted: impl Fn(&str) -> bool) -> Result<Vec<Path>, String> {
    let name = sketch["name"].as_str().unwrap_or("?");
    let plane = &sketch["world_plane"];
    let (Some(origin), Some(x), Some(y)) = (v3(&plane["origin"]), v3(&plane["x_dir"]), v3(&plane["y_dir"])) else {
        return Err(format!("sketch {name} has no plane"));
    };
    let facing = dot(cross(x, y), frame.n);
    if facing.abs() < PARALLEL {
        return Err(format!("sketch {name} is not parallel to the face the router cuts into"));
    }
    let flat = |p: P2| frame.flat([0, 1, 2].map(|k| origin[k] + p[0] * x[k] + p[1] * y[k]));

    let mut out = Vec::new();
    for c in sketch["curves"].as_array().into_iter().flatten() {
        let id = c["id"].as_str().unwrap_or("");
        if c["construction"].as_bool() == Some(true) || !wanted(id) {
            continue;
        }
        let kind = c["type"].as_str().unwrap_or("unknown");
        let point = |key: &str| numbers::<2>(&c[key]).ok_or_else(|| format!("curve {id} of sketch {name} has no {key}"));
        let size = |key: &str| c[key].as_f64().ok_or_else(|| format!("curve {id} of sketch {name} has no {key}"));
        out.push(match kind {
            "line" => Path::polyline(&[flat(point("start_at")?), flat(point("end_at")?)]),
            "circle" => Path::circle(Circle { center: flat(point("center_at")?), radius: size("radius")? }),
            "arc" => {
                let circle = Circle { center: flat(point("center_at")?), radius: size("radius")? };
                let angle = |p: P2| (p[1] - circle.center[1]).atan2(p[0] - circle.center[0]);
                let (a, b) = (angle(flat(point("start_at")?)), angle(flat(point("end_at")?)));
                // Arcs run counter-clockwise in their sketch, so clockwise in one seen from behind.
                let sweep = if facing > 0.0 { (b - a).rem_euclid(TAU) } else { -(a - b).rem_euclid(TAU) };
                Path::arc(circle, a, sweep)
            }
            "ellipse" => {
                let (center, major, minor) = (point("center_at")?, point("major_at")?, size("minor_radius")?);
                let a = [major[0] - center[0], major[1] - center[1]];
                let long = dist(major, center);
                let b = [-a[1] / long * minor, a[0] / long * minor];
                let n = steps(TAU, long.max(minor), tol);
                let points: Vec<P2> = (0..=n)
                    .map(|i| {
                        let (s, k) = (f64::from(i % n) * TAU / f64::from(n)).sin_cos();
                        flat([center[0] + k * a[0] + s * b[0], center[1] + k * a[1] + s * b[1]])
                    })
                    .collect();
                Path { closed: true, ..Path::polyline(&points) }
            }
            "conic" => {
                let (a, apex, b, rho) = (point("start_at")?, point("apex_at")?, point("end_at")?, size("rho")?);
                let w = rho / (1.0 - rho);
                let n = steps(TAU / 2.0, dist(a, apex) + dist(apex, b), tol);
                let points: Vec<P2> = (0..=n)
                    .map(|i| {
                        let t = f64::from(i) / f64::from(n);
                        let (p, q, r) = ((1.0 - t) * (1.0 - t), 2.0 * w * t * (1.0 - t), t * t);
                        flat([0, 1].map(|k| (p * a[k] + q * apex[k] + r * b[k]) / (p + q + r)))
                    })
                    .collect();
                Path::polyline(&points)
            }
            // The app does not say where a spline runs between its points, so don't guess.
            _ => return Err(format!("curve {id} of sketch {name} is a {kind}, which can't be exported as a line cut: use lines, arcs, circles, ellipses or conics")),
        });
    }
    Ok(out)
}

/// How many chords keep within `tol` of a curve that turns `angle` with radius at most `r`.
fn steps(angle: f64, r: f64, tol: f64) -> u32 {
    let step = 2.0 * (1.0 - (tol / r).min(0.5)).acos();
    ((angle / step).ceil() as u32).clamp(4, 2000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::Seg;
    use serde_json::json;

    fn arc(y_dir: V3) -> Path {
        let s = json!({"name": "S", "world_plane": {"origin": [0, 0, 5], "x_dir": [1, 0, 0], "y_dir": y_dir},
            "curves": [{"id": "a", "type": "arc", "construction": false, "center_at": [0, 0], "radius": 10, "start_at": [10, 0], "end_at": [0, 10]}]});
        paths(&s, &Frame::new([0.0, 0.0, 1.0]), 0.02, |_| true).unwrap().remove(0)
    }

    #[test]
    fn an_arc_keeps_its_short_way_seen_from_either_side() {
        for (y, ccw) in [(1.0, true), (-1.0, false)] {
            let p = arc([0.0, y, 0.0]);
            assert_eq!(p.segs.len(), 1);
            assert!(dist(p.end(), [0.0, 10.0 * y]) < 1e-9);
            assert!(matches!(p.segs[0], Seg::Arc { ccw: c, .. } if c == ccw));
        }
    }

    #[test]
    fn a_tilted_sketch_and_a_spline_are_refused() {
        let mut s = json!({"name": "S", "world_plane": {"origin": [0, 0, 0], "x_dir": [1, 0, 0], "y_dir": [0, 0, 1]}, "curves": []});
        let frame = Frame::new([0.0, 0.0, 1.0]);
        assert!(paths(&s, &frame, 0.02, |_| true).unwrap_err().contains("not parallel"));
        s["world_plane"]["y_dir"] = json!([0, 1, 0]);
        s["curves"] = json!([{"id": "s1", "type": "spline", "construction": false}]);
        assert!(paths(&s, &frame, 0.02, |_| true).unwrap_err().contains("spline"));
    }
}
