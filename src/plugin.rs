//! The plugin's one entry. While its dialog is open, the live preview stands a red cutter in the 3D
//! view at every place the cutter can't reach; Run writes the SVG file.

use super::craft::plugin::log::{Level, log};
use super::craft::plugin::types::PluginError;
use super::craft::plugin::{control, files};
use super::exports::craft::plugin::{dialog_provider, entry};
use super::{Planned, invalid, number, plan, run};
use crate::geom::{Cut, Kind, Part};
use crate::path::{Circle, Path};
use crate::{check, svg};
use serde_json::{Value, json};

/// The folder the user picks when installing, by its name in the manifest.
const FOLDER: &str = "exports";

/// The most cutters drawn: a run may make 256 calls. The text still counts every place.
const MOST: usize = 100;

/// The most faces the text under the field is worked out for. SolidCraft gives a dialog hook 250 ms
/// of computing; a plate with 50 blind holes took 95 ms.
const HOOK_FACES: usize = 60;

/// SolidCraft writes files of up to 1 MiB for a plugin.
const FILE_SIZE: usize = 1024 * 1024;

struct ShaperOrigin;

fn parse(text: &str) -> Result<Value, PluginError> {
    let text = if text.trim().is_empty() { "{}" } else { text };
    serde_json::from_str(text).map_err(|e| invalid("params", e))
}

/// What the cutter check found, in words.
fn summary(plans: &[Planned], cutter: f64) -> String {
    let found: Vec<String> = plans
        .iter()
        .filter(|p| !p.issues.is_empty())
        .map(|p| format!("{}: {}", p.body, check::describe(&p.issues, cutter, 8)))
        .collect();
    if found.is_empty() {
        return format!("The {cutter} mm cutter reaches everything.");
    }
    let n: usize = plans.iter().map(|p| p.issues.len()).sum();
    format!("The {cutter} mm cutter does not reach {n} place{}. {}", if n == 1 { "" } else { "s" }, found.join(". "))
}

/// Stands a red cutter at each place, from the bottom of the cut to above the part.
fn draw(plans: &[Planned], cutter: f64) -> Result<(), PluginError> {
    let mut names = Vec::new();
    for (p, i) in plans.iter().flat_map(|p| p.issues.iter().map(move |i| (p, i))).take(MOST) {
        let name = format!("Cutter check {}", names.len() + 1);
        let height = i.depth + cutter.max(10.0);
        run(
            "solid.cylinder",
            json!({"diameter": cutter, "height": height, "base": p.frame.lift(i.at, p.part.top - i.depth), "axis": p.frame.n, "body_name": name}),
        )?;
        names.push(name);
    }
    if !names.is_empty() {
        run("appearance.assign", json!({"bodies": names, "color": "#ff2020", "opacity": 0.6}))?;
    }
    Ok(())
}

/// The places the cutter can't reach, for scripts and agents.
fn places(plans: &[Planned], cutter: f64) -> Vec<Value> {
    let place = |p: &Planned, i: &check::Issue| {
        json!({
            "body": p.body,
            "at": p.frame.lift(i.at, p.part.top),
            "depth": i.depth,
            "reason": check::describe(std::slice::from_ref(i), cutter, 1),
        })
    };
    plans.iter().flat_map(|p| p.issues.iter().map(move |i| place(p, i))).collect()
}

/// The cuts as an SVG file.
fn drawing(o: &Value, plans: Vec<Planned>, cutter: f64) -> Result<String, PluginError> {
    let gap = number(o, "gap", 10.0, 0.0)?;
    let anchor = match o["anchor"].as_str().unwrap_or("none") {
        "none" => None,
        "lower_left" => Some([0.0, 0.0]),
        "lower_right" => Some([1.0, 0.0]),
        "upper_left" => Some([0.0, 1.0]),
        "upper_right" => Some([1.0, 1.0]),
        "center" => Some([0.5, 0.5]),
        a => return Err(invalid("anchor", format!("there is no anchor position {a}"))),
    };
    let stop = match o["cutter_check"].as_str().unwrap_or("stop") {
        "stop" => true,
        "mark" => false,
        c => return Err(invalid("cutter_check", format!("there is no choice {c}"))),
    };

    let mut parts: Vec<(String, Part)> = Vec::new();
    let mut unreachable: Vec<String> = Vec::new();
    for p in plans {
        let (body, mut part) = (p.body, p.part);
        if !p.issues.is_empty() {
            let found = check::describe(&p.issues, cutter, 8);
            unreachable.push(format!("{body}: {found}"));
            part.warnings.push(format!("not reached by a {cutter} mm cutter, marked with guide circles: {found}"));
            let circles = p.issues.iter().map(|i| Path::circle(Circle { center: i.at, radius: cutter / 2.0 }));
            part.cuts.extend(circles.map(|p| Cut { kind: Kind::Guide, depth: None, paths: vec![p] }));
        }
        for w in &part.warnings {
            log(Level::Warn, &format!("{body}: {w}"));
        }
        parts.push((body, part));
    }
    if parts.len() > 1 && gap < cutter {
        unreachable.push(format!("the gap between the parts is only {gap} mm"));
    }
    if stop && !unreachable.is_empty() {
        let found = unreachable.join(". ");
        return Err(invalid("cutter", format!("a {cutter} mm cutter does not reach everything. {found}. To export anyway, set Cutter check to Mark in the file")));
    }
    control::progress(1.0, "Writing the SVG");
    Ok(svg::write(&parts, gap, anchor))
}

/// The name of the file to write: the one given, or the design's.
fn file_name(o: &Value) -> Result<String, PluginError> {
    let bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    let given = o["file_name"].as_str().unwrap_or("").trim();
    let mut name = if given.is_empty() {
        let design = run("document.inspect", json!({"timeline": false}))?;
        design["name"].as_str().unwrap_or("").replace(bad, "_").trim_matches(['.', ' ']).to_string()
    } else {
        given.to_string()
    };
    if name.is_empty() {
        name = "shaper".into();
    }
    if name.contains(bad) || name.starts_with('.') || name.len() > 200 {
        return Err(invalid("file_name", "give a plain file name without a folder"));
    }
    if !name.to_lowercase().ends_with(".svg") {
        name.push_str(".svg");
    }
    Ok(name)
}

impl entry::Guest for ShaperOrigin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        if entry != "export" {
            return Err(invalid("entry", format!("there is no entry {entry}")));
        }
        let o = parse(&params)?;
        let cutter = number(&o, "cutter", 0.0, 0.0)?;
        let plans = plan(&o, usize::MAX)?;
        let mut reply = json!({"places": places(&plans, cutter)});
        if cutter > 0.0 {
            reply["check"] = json!(summary(&plans, cutter));
        }
        // A preview runs on a copy of the design that is thrown away, so the cutters never stay.
        if run("plugin.preview", json!({}))?["preview"] == true {
            draw(&plans, cutter)?;
            return Ok(reply.to_string());
        }
        let text = drawing(&o, plans, cutter)?;
        if text.len() > FILE_SIZE {
            return Err(invalid("tolerance", "the file would be larger than 1 MiB. Raise the curve tolerance or export fewer bodies"));
        }
        let name = file_name(&o)?;
        // Only a file that is not there answers with an error here; any other trouble ends the run.
        if !o["overwrite"].as_bool().unwrap_or(false) && files::read_file(FOLDER, &name).is_ok() {
            return Err(invalid("file_name", format!("{name} is already there. Give another name, or turn on Replace existing file")));
        }
        files::write_file(FOLDER, &name, text.as_bytes())?;
        log(Level::Info, &format!("Exported {name}"));
        reply["file"] = json!(name);
        Ok(reply.to_string())
    }
}

impl dialog_provider::Guest for ShaperOrigin {
    /// The result of the check as a line under the cutter's diameter.
    fn update_fields(_entry: String, values: String) -> Result<String, PluginError> {
        let check = |o: Value| {
            let cutter = number(&o, "cutter", 0.0, 0.0)?;
            if cutter == 0.0 {
                return Ok("Enter a diameter to see in the 3D view where the cutter does not fit.".into());
            }
            Ok(summary(&plan(&o, HOOK_FACES)?, cutter))
        };
        let text: String = match parse(&values).and_then(check) {
            Ok(text) => text,
            Err(PluginError::LimitExceeded(_)) => "Too much detail to list here: red cutters in the 3D view mark the places.".into(),
            // The preview shows why it failed.
            Err(_) => return Ok("{}".into()),
        };
        // A hint holds 1024 bytes.
        let mut end = text.len().min(1000);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let more = if end < text.len() { "…" } else { "" };
        Ok(json!({"cutter": {"hint": format!("{}{more}", &text[..end])}}).to_string())
    }
}

super::export!(ShaperOrigin with_types_in super);
