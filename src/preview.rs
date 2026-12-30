//! The Cutter Check plugin: shows in the 3D view, while its dialog is open, where a cutter does
//! not fit. A red cutter stands at each place.

use super::craft::plugin::log::{Level, log};
use super::craft::plugin::types::PluginError;
use super::exports::craft::plugin::{dialog_provider, entry};
use super::{Planned, invalid, number, plan, run};
use crate::check;
use serde_json::{Value, json};

/// The most cutters drawn: a run may make 256 calls. The text still counts every place.
const MOST: usize = 100;

/// The most faces the text under the field is worked out for. SolidCraft gives a dialog hook 250 ms
/// of computing; a plate with 50 blind holes took 95 ms.
const HOOK_FACES: usize = 60;

struct CutterCheck;

/// What was found, in words.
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

fn parse(text: &str) -> Result<(Value, f64), PluginError> {
    let o: Value = serde_json::from_str(text).map_err(|e| invalid("params", e))?;
    let cutter = number(&o, "cutter", 6.0, 0.1)?;
    let mut o = if o.is_object() { o } else { json!({}) };
    o["cutter"] = json!(cutter);
    Ok((o, cutter))
}

impl entry::Guest for CutterCheck {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        if entry != "check" {
            return Err(invalid("entry", format!("there is no entry {entry}")));
        }
        let (o, cutter) = parse(&params)?;
        let plans = plan(&o, usize::MAX)?;
        let text = summary(&plans, cutter);
        // Run keeps nothing: the cutters are for looking at, and would be exported with the part.
        if run("plugin.preview", json!({}))?["preview"] == true {
            draw(&plans, cutter)?;
        } else {
            log(Level::Info, &text);
        }
        let places: Vec<Value> = plans
            .iter()
            .flat_map(|p| {
                p.issues.iter().map(move |i| {
                    json!({
                        "body": p.body,
                        "at": p.frame.lift(i.at, p.part.top),
                        "depth": i.depth,
                        "reason": check::describe(std::slice::from_ref(i), cutter, 1),
                    })
                })
            })
            .collect();
        Ok(json!({"text": text, "places": places}).to_string())
    }
}

impl dialog_provider::Guest for CutterCheck {
    /// The result as a line under the cutter's diameter.
    fn update_fields(_entry: String, values: String) -> Result<String, PluginError> {
        let text = match parse(&values).and_then(|(o, cutter)| Ok(summary(&plan(&o, HOOK_FACES)?, cutter))) {
            Ok(text) => text,
            Err(PluginError::LimitExceeded(_)) => {
                "Too much detail to list here: red cutters in the 3D view mark the places, and Run lists them.".into()
            }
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

super::export!(CutterCheck with_types_in super);
