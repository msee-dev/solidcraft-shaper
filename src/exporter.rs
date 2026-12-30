//! The exporter plugin: the cuts as an SVG file.

use super::craft::plugin::control;
use super::craft::plugin::log::{Level, log};
use super::craft::plugin::types::PluginError;
use super::exports::craft::plugin::formats_provider::Guest;
use super::{invalid, number, plan};
use crate::geom::{Cut, Kind, Part};
use crate::path::{Circle, Path};
use crate::{check, svg};
use serde_json::Value;

struct Exporter;

fn export(o: &Value) -> Result<String, PluginError> {
    let gap = number(o, "gap", 10.0, 0.0)?;
    let cutter = number(o, "cutter", 0.0, 0.0)?;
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
    for p in plan(o, usize::MAX)? {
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

super::export!(Exporter with_types_in super);
