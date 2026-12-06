//! `damage-lab explain` and `eval`: one hit of an observation written as JSON, through the real pipeline (phase 5
//! D92, D93). `explain` prints every stage, modifier and roll of the least hit of the landing the observation names;
//! `eval` answers JSON: the least and most damage and the named intermediates of the least hit.

use std::fmt::Write as _;

use content::Formula;
use rules::combat::{Forced, HitOutcome, Pick, Recorded, hit};
use serde_json::{Value, json};

use crate::case::Observation;
use crate::check::replay;

/// The least hit of the observation's landing, traced.
fn least(observation: &Observation, formula: &Formula) -> Result<(HitOutcome, Recorded), String> {
    let built = observation.build()?;
    let ctx = observation.context(&built);
    let mut rolls = Forced {
        hit: true,
        crit: observation.rolls.crit,
        procs: observation.rolls.procs,
        range: Pick::Min,
        low_damage: Pick::Min,
    };
    let mut trace = Recorded::new();
    let outcome = hit(&ctx, formula, &mut rolls, &mut trace);
    Ok((outcome, trace))
}

/// The breakdown of the least hit, one line per event.
pub fn explain(observation: &Observation, formula: &Formula) -> Result<String, String> {
    let (outcome, trace) = least(observation, formula)?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{}: {} {} (least roll)",
        observation.name,
        outcome.landing.name(),
        outcome.damage
    );
    for event in &trace.events {
        match event {
            rules::combat::Event::Stage(stage) => {
                let inputs: Vec<String> = stage
                    .inputs
                    .iter()
                    .map(|input| format!("{}={}", input.name, input.value))
                    .collect();
                let _ = writeln!(
                    out,
                    "  {:<15} {:>8} ({}) {}",
                    stage.step.name(),
                    stage.output,
                    stage.rounding.name(),
                    inputs.join(" ")
                );
            }
            rules::combat::Event::Modifier(modifier) => {
                let mark = modifier.status.map_or("-", effects::Verification::name);
                let _ = writeln!(
                    out,
                    "    + {} {} {} via {} [{}]",
                    modifier.source.side.name(),
                    modifier.target.name(),
                    modifier.value,
                    modifier.via.name(),
                    mark
                );
            }
            rules::combat::Event::Roll(roll) => {
                let _ = writeln!(
                    out,
                    "    roll {} {}..{} -> {}",
                    roll.kind.name(),
                    roll.low,
                    roll.high,
                    roll.value
                );
            }
        }
    }
    Ok(out)
}

/// The JSON answer for one observation.
pub fn eval(observation: &Observation, formula: &Formula) -> Value {
    let range = replay(observation, formula);
    let least = least(observation, formula);
    match (range, least) {
        (Ok(range), Ok((outcome, _))) => {
            let v = outcome.values;
            json!({
                "name": observation.name,
                "landing": outcome.landing.name(),
                "min": range.min,
                "max": range.max,
                "values": {
                    "roll": v.roll, "base": v.base, "defence": v.defence, "physical": v.physical,
                    "level_correction": v.level_correction, "morale": v.morale,
                    "physical_after_b": v.physical_after_b, "element": v.element, "sum": v.sum, "total": v.total,
                },
            })
        }
        (Err(error), _) | (_, Err(error)) => json!({ "name": observation.name, "error": error }),
    }
}
