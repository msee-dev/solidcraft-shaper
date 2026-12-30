//! The WebAssembly side: reads the design through SolidCraft's commands and runs the export.

wit_bindgen::generate!({ path: "wit", world: "exporter-plugin" });

use serde_json::{Value, json};

use crate::geom::{self, Cut, Cylinder, Frame, Kind, Part, Solid, V3, dot, normalize};
use crate::path::{Circle, Path, chain};
use crate::sketch::{self, v3};
use crate::{check, place, svg};
use craft::plugin::log::{Level, log};
use craft::plugin::types::{CommandFailure, FieldFailure, PluginError};
use craft::plugin::{commands, control};
use exports::craft::plugin::formats_provider::Guest;

struct Exporter;

fn invalid(field: &str, reason: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure { field: field.into(), reason: reason.to_string() })
}

fn run(command: &str, args: Value) -> Result<Value, PluginError> {
    let failed = |reason: String| PluginError::CommandFailed(CommandFailure { command: command.into(), reason });
    serde_json::from_str(&commands::run(command, &args.to_string())?).map_err(|e| failed(e.to_string()))
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

/// The body in world coordinates, with its faces as `model.faces` lists them.
fn read(body: &str, tolerance: f64, components: &Value) -> Result<(Solid, Vec<Value>), PluginError> {
    let mut tol = tolerance;
    let mut source = body;
    let mesh = loop {
        match run("model.mesh", json!({"body": source, "tolerance": tol})) {
            Ok(m) => break m,
            // A placed copy is named "<body> (<occurrence>)" and has the mesh of its original.
            // `place::find` checks the result against the copy's own faces.
            Err(PluginError::CommandFailed(f)) if f.reason.contains("unknown body") && source.contains(" (") => {
                source = source.rsplit_once(" (").map_or(source, |(name, _)| name);
            }
            // SolidCraft limits the triangles it hands over. Coarser chords still give exact
            // arcs, since those come from the body's cylinders.
            Err(PluginError::CommandFailed(f)) if f.reason.contains("budget") && tol < 1.0 => tol *= 2.0,
            Err(e) => return Err(e),
        }
    };
    if tol > tolerance {
        log(Level::Warn, &format!("{body} is very detailed: free-form curves are followed within {tol:.2} mm"));
    }
    let faces = list(&run("model.faces", json!({"body": body}))?["faces"]).to_vec();
    let local: Vec<V3> = list(&mesh["positions"]).iter().filter_map(v3).collect();
    let index = |t: &Value, k: usize| t[k].as_u64().filter(|&i| (i as usize) < local.len()).map(|i| i as u32);
    let triangles = list(&mesh["triangles"]).iter().filter_map(|t| Some([index(t, 0)?, index(t, 1)?, index(t, 2)?])).collect();
    let placement = place::find(components, mesh["component"].as_u64().unwrap_or(0), &local, &faces)
        .ok_or_else(|| PluginError::Unsupported(format!("can't tell where {body} is placed in the design")))?;
    let cylinders = faces
        .iter()
        .filter_map(|f| {
            let c = &f["cylinder"];
            Some(Cylinder { origin: v3(&c["origin"])?, axis: v3(&c["axis"])?, radius: c["radius"].as_f64()? })
        })
        .collect();
    let positions = local.iter().map(|&p| place::apply(&placement, p)).collect();
    Ok((Solid { positions, triangles, cylinders, tolerance: tol }, faces))
}

/// The picked sketch curves as cuts, one per connected run of curves.
fn lines(o: &Value, field: &str, kind: Kind, depth: Option<f64>, frame: &Frame, tol: f64) -> Result<Vec<Cut>, PluginError> {
    let whole = o["whole_sketch"].as_bool().unwrap_or(true);
    let mut picks: Vec<(u64, Vec<&str>)> = Vec::new();
    for p in list(&o[field]) {
        let (Some(sketch), Some(id)) = (p["sketch"].as_u64(), p["id"].as_str()) else {
            return Err(invalid(field, "pick sketch curves"));
        };
        match picks.iter_mut().find(|(s, _)| *s == sketch) {
            Some((_, ids)) => ids.push(id),
            None => picks.push((sketch, vec![id])),
        }
    }
    let mut cuts = Vec::new();
    for (id, ids) in picks {
        let data = run("sketch.inspect", json!({"sketch": id}))?;
        let paths = sketch::paths(&data, frame, tol, |c| whole || ids.contains(&c)).map_err(|e| invalid(field, e))?;
        if paths.is_empty() {
            return Err(invalid(field, "the picked curves are construction lines or no longer there"));
        }
        cuts.extend(chain(paths).into_iter().map(|p| Cut { kind, depth, paths: vec![p] }));
    }
    Ok(cuts)
}

fn direction(side: &str) -> Option<V3> {
    Some(match side {
        "+X" => [1.0, 0.0, 0.0],
        "-X" => [-1.0, 0.0, 0.0],
        "+Y" => [0.0, 1.0, 0.0],
        "-Y" => [0.0, -1.0, 0.0],
        "+Z" => [0.0, 0.0, 1.0],
        "-Z" => [0.0, 0.0, -1.0],
        _ => return None,
    })
}

fn export(o: &Value) -> Result<String, PluginError> {
    let number = |key: &str, default: f64, min: f64| match o[key].as_f64().unwrap_or(default) {
        x if x.is_finite() && x >= min => Ok(x),
        _ => Err(invalid(key, format!("must be at least {min} mm"))),
    };
    let tolerance = number("tolerance", 0.02, 0.001)?;
    let gap = number("gap", 10.0, 0.0)?;
    let through_extra = number("through_extra", 0.0, 0.0)?;
    let online_depth = number("online_depth", 1.0, 0.0)?;
    let anchor = match o["anchor"].as_str().unwrap_or("none") {
        "none" => None,
        "lower_left" => Some([0.0, 0.0]),
        "lower_right" => Some([1.0, 0.0]),
        "upper_left" => Some([0.0, 1.0]),
        "upper_right" => Some([1.0, 1.0]),
        "center" => Some([0.5, 0.5]),
        a => return Err(invalid("anchor", format!("there is no anchor position {a}"))),
    };
    let side = match o["side"].as_str().unwrap_or("auto") {
        "auto" => None,
        s => Some(direction(s).ok_or_else(|| invalid("side", format!("there is no side {s}")))?),
    };
    let cutter = number("cutter", 0.0, 0.0)?;
    let stop = match o["cutter_check"].as_str().unwrap_or("stop") {
        "stop" => true,
        "mark" => false,
        c => return Err(invalid("cutter_check", format!("there is no choice {c}"))),
    };
    let mut unreachable: Vec<String> = Vec::new();
    let face = list(&o["face"]).first();
    let only_face = match o["scope"].as_str().unwrap_or("face") {
        "face" => true,
        "part" => false,
        s => return Err(invalid("scope", format!("there is no choice {s}"))),
    };
    let outline = match o["outline_cut"].as_str().unwrap_or("outside") {
        "outside" => Kind::Exterior,
        "inside" => Kind::Interior,
        "online" => Kind::Online,
        "pocket" => Kind::Pocket,
        c => return Err(invalid("outline_cut", format!("there is no cut type {c}"))),
    };
    let outline_depth = Some(number("outline_depth", 0.0, 0.0)?).filter(|d| *d > 0.0);

    let design = run("document.inspect", json!({"timeline": false}))?;
    let known: Vec<(&str, bool)> =
        list(&design["bodies"]).iter().filter_map(|b| Some((b["name"].as_str()?, b["visible"].as_bool().unwrap_or(true)))).collect();
    let mut bodies: Vec<&str> = list(&o["bodies"]).iter().filter_map(Value::as_str).collect();
    if bodies.is_empty() {
        bodies = match face.and_then(|f| f["body"].as_str()) {
            Some(body) => vec![body],
            None => known.iter().filter(|b| b.1).map(|b| b.0).collect(),
        };
    }
    if let Some(b) = bodies.iter().find(|b| !known.iter().any(|k| k.0 == **b)) {
        return Err(invalid("bodies", format!("there is no body {b}")));
    }
    if bodies.is_empty() {
        return Err(PluginError::Unsupported("the design has no visible body to export".into()));
    }
    let single = |field: &str| match bodies.len() {
        1 => Ok(()),
        n => Err(invalid(field, format!("this works with one body, but {n} are exported: choose one under Bodies"))),
    };
    if let Some(f) = face {
        single("face")?;
        if f["body"].as_str().is_some_and(|b| b != bodies[0]) {
            return Err(invalid("face", "the face belongs to another body than the one to export"));
        }
    }
    for field in ["online", "guides"] {
        if !list(&o[field]).is_empty() {
            single(field)?;
        }
    }

    let components = run("component.list", json!({}))?;
    let mut parts: Vec<(String, Part)> = Vec::new();
    for (i, body) in bodies.iter().enumerate() {
        if control::cancelled() {
            return Err(PluginError::Cancelled);
        }
        control::progress(i as f32 / bodies.len() as f32, &format!("Reading {body}"));
        let (solid, faces) = read(body, tolerance, &components)?;
        let refuse = |e: &str| PluginError::Unsupported(format!("{body}: {e}"));
        let (n, top, picked) = if let Some(pick) = face {
            let f = faces
                .iter()
                .find(|f| f["index"].is_u64() && f["index"] == pick["index"])
                .ok_or_else(|| invalid("face", "the picked face is no longer there"))?;
            let (Some(n), Some(at)) = (v3(&f["plane_normal"]).and_then(normalize), v3(&f["point"])) else {
                return Err(invalid("face", "pick a flat face"));
            };
            (n, Some(dot(at, n)), Some((at, f["area"].as_f64().unwrap_or(0.0))))
        } else {
            (side.or_else(|| solid.auto_direction()).ok_or_else(|| refuse("it has no surface"))?, None, None)
        };
        let frame = Frame::new(n);
        let options = geom::Options {
            face: picked.filter(|_| only_face).map(|(at, area)| geom::Face { at: frame.flat(at), area }),
            outline,
            outline_depth,
            top,
            pockets: o["pockets"].as_bool().unwrap_or(true),
            extend: o["extend_pockets"].as_bool().unwrap_or(true),
            through_extra,
        };
        let mut part = geom::part(&solid, &frame, &options).map_err(|e| refuse(&e))?;
        if cutter > 0.0 {
            let issues = check::check(&part, cutter, solid.tolerance);
            if !issues.is_empty() {
                let found = check::describe(&issues, cutter, 8);
                unreachable.push(format!("{body}: {found}"));
                part.warnings.push(format!("not reached by a {cutter} mm cutter, marked with guide circles: {found}"));
                let circles = issues.iter().map(|i| Path::circle(Circle { center: i.at, radius: cutter / 2.0 }));
                part.cuts.extend(circles.map(|p| Cut { kind: Kind::Guide, depth: None, paths: vec![p] }));
            }
        }
        part.cuts.extend(lines(o, "online", Kind::Online, Some(online_depth), &frame, solid.tolerance)?);
        part.cuts.extend(lines(o, "guides", Kind::Guide, None, &frame, solid.tolerance)?);
        for w in &part.warnings {
            log(Level::Warn, &format!("{body}: {w}"));
        }
        parts.push((body.to_string(), part));
    }
    if bodies.len() > 1 && gap < cutter {
        unreachable.push(format!("the gap between the parts is only {gap} mm"));
    }
    if stop && !unreachable.is_empty() {
        let found = unreachable.join(". ");
        return Err(invalid("cutter", format!("a {cutter} mm cutter does not reach everything. {found}. To export anyway, set Cutter check to Mark in the file")));
    }
    control::progress(1.0, "Writing the SVG");
    Ok(svg::write(&parts, gap, anchor))
}

impl Guest for Exporter {
    fn export_file(slot: String, options: String) -> Result<Vec<u8>, PluginError> {
        if slot != "svg" {
            return Err(invalid("slot", format!("there is no export {slot}")));
        }
        let options = if options.trim().is_empty() { "{}" } else { &options };
        let options: Value = serde_json::from_str(options).map_err(|e| invalid("options", e))?;
        export(&options).map(String::into_bytes)
    }
}

export!(Exporter);
