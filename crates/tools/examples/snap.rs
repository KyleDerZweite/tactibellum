//! Paired placement audit. Input is a tournament row and its eval-corpus score, tab separated.
use serde_json::{Value as V, json};
use std::io::{self, BufRead};
use std::sync::atomic::AtomicBool;
use tb_domain::{PatchData, Position};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let patch = PatchData::bundled();
    let mode = std::env::args().nth(1).ok_or("expected legacy or grid")?;
    if !matches!(mode.as_str(), "grid" | "legacy") {
        return Err("unknown anchor set".into());
    }
    for line in io::stdin().lock().lines() {
        let line = line?;
        let (raw, score) = line.split_once('\t').ok_or("missing paired reference")?;
        let row: V = serde_json::from_str(raw)?;
        let reference: V = serde_json::from_str(score)?;
        if ["battle", "round", "build"]
            .iter()
            .any(|k| row[k] != reference[k])
            || row["simulator_build"] != tb_combat::game_build()
        {
            return Err("mismatched reference".into());
        }
        let mut wire = row["layout"].clone();
        let mut distances = Vec::new();
        let mut missed = 0;
        let mut changed = false;
        let mut turned = 0;
        if !wire.is_null() {
            let layout: tb_combat::Deployment = serde_json::from_value(wire.clone())?;
            let mut board = layout.snapshot()?;
            for key in ["blue", "red"] {
                for placement in wire[key]["units"].as_array_mut().ok_or("missing units")? {
                    if placement["source"] != "joined" {
                        continue;
                    }
                    let index = placement["index"].to_string();
                    let own = board.players.get_mut(key).ok_or("seat")?;
                    let i = own
                        .units
                        .iter()
                        .position(|u| u.instance_id == index)
                        .ok_or("unit")?;
                    let mut unit = own.units.remove(i);
                    let at = Position {
                        x: unit.x,
                        y: unit.y,
                    };
                    let rotated = unit.orientation == Some(90.);
                    let snap = tb_actions::nearest_anchor(
                        &board,
                        key == "red",
                        &unit,
                        mode == "legacy",
                        patch,
                    );
                    if let Some((pos, turn)) = snap {
                        let distance = (at.x - pos.x).hypot(at.y - pos.y);
                        distances.push(distance);
                        turned += usize::from(turn != rotated);
                        if distance > 0. || turn != rotated {
                            changed = true;
                            let sign = if key == "red" { -1. } else { 1. };
                            placement["position"] =
                                json!({"x":(sign*pos.x) as i32,"y":(sign*pos.y) as i32});
                            placement["rotated"] = json!(turn);
                            placement["travelling"] = json!(pos.x.abs() > 300.);
                            unit.x = pos.x;
                            unit.y = pos.y;
                            unit.orientation = turn.then_some(90.);
                        }
                    } else {
                        missed += 1;
                    }
                    board
                        .players
                        .get_mut(key)
                        .expect("snapshot seat exists")
                        .units
                        .insert(i, unit);
                }
            }
        }
        let damage = if !changed || reference["damage"].is_null() {
            reference["damage"].clone()
        } else {
            let deployment = serde_json::from_value(wire)?;
            json!(
                tb_combat::fight(deployment, &AtomicBool::new(false))
                    .inspect_err(|e| eprintln!("{e}"))
                    .ok()
            )
        };
        println!(
            "{}",
            json!({"battle":row["battle"],"round":row["round"],"mode":mode,"distances":distances,"missed":missed,"rotation_changes":turned,"changed":changed,"original":reference["damage"],"snapped":damage})
        );
    }
    Ok(())
}
