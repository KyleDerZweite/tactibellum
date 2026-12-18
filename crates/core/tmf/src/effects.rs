//! Preserve every effect point and the original payload for non-circular geometry.
use serde_json::{Value as V, json};

use crate::{error::Result, pilot::number, schema::Tables};

pub(crate) fn append(
    t: &mut Tables,
    id: &str,
    board: &tb_domain::RoundSnapshot,
    wire: &V,
    preview: &V,
) -> Result<()> {
    let objects = preview["objects"].as_array().ok_or("missing preview")?;
    let round = board.round_number;
    let mut uid = 0;
    for (side, key) in ["blue", "red"].into_iter().enumerate() {
        let state = &board.players[key];
        let layout = &wire[key];
        let sign = if side == 0 { 1. } else { -1. };
        let mut globals = Vec::new();
        let mut emit = |kind: &str,
                        effect: i32,
                        x: f64,
                        y: f64,
                        shape: Option<(i64, i64)>,
                        payload: &V| {
            let object = objects.iter().find(|o| {
                if o["side"] != key {
                    return false;
                }
                match kind {
                    "construction" => o["kind"] == "construction" && o["index"] == payload["index"],
                    "device" => {
                        (o["kind"] == "contraption" || o["kind"] == "shield")
                            && o["index"] == payload["index"]
                    }
                    "standing_zone" if effect == 800001 => {
                        o["kind"] == "shield"
                            && o["index"].is_null()
                            && o["members"][0]["position"]["x"].as_f64() == Some(sign * x)
                            && o["members"][0]["position"]["y"].as_f64() == Some(sign * y)
                    }
                    _ => false,
                }
            });
            let members = object.and_then(|o| o["members"].as_array());
            let hp = members
                .into_iter()
                .flatten()
                .filter_map(|m| {
                    m["life"]["current"]
                        .as_f64()
                        .or_else(|| m["energy"]["current"].as_f64())
                })
                .reduce(|a, b| a + b);
            let radius = members
                .and_then(|m| m.first())
                .and_then(|m| m["radius"].as_f64().or_else(|| m["splash_radius"].as_f64()));
            t[6].push(json!({"match_id":id,"round":round,"phase":"pre_combat","side":side,"effect_uid":uid,"kind":kind,"effect_source":"mechcore","effect_id":effect,"x":x,"y":y,"radius":radius,"hp_or_energy":hp,"footprint_w":shape.map(|p|p.0),"footprint_h":shape.map(|p|p.1),"payload":payload.to_string()}));
            uid += 1;
        };
        for (field, kind) in [
            ("constructions", "construction"),
            ("contraptions", "device"),
        ] {
            for d in layout[field].as_array().into_iter().flatten() {
                let name = d["name"].as_str().ok_or("effect name")?;
                let (effect, shape) = tb_combat::placement_geometry(name, kind == "construction")
                    .ok_or("unknown placement")?;
                emit(
                    kind,
                    effect,
                    sign * number(&d["position"]["x"])?,
                    sign * number(&d["position"]["y"])?,
                    shape,
                    d,
                );
            }
        }
        for spell in &state.active_spells {
            let effect = spell.id.parse()?;
            if let Some(at) = spell.position {
                let payload = serde_json::to_value(spell)?;
                for p in std::iter::once(&at).chain(&spell.additional_positions) {
                    emit("targeted_spell", effect, p.x, p.y, None, &payload);
                }
            } else {
                globals.push(effect);
            }
        }
        for skill in layout["battle_skills"].as_array().into_iter().flatten() {
            let zone = &skill["standing"];
            if zone.is_null() {
                continue;
            }
            let (effect, points) = if let Some(points) = zone["control_points"].as_array() {
                (400002, points.as_slice())
            } else {
                (800001, std::slice::from_ref(&zone["position"]))
            };
            for p in points {
                emit(
                    "standing_zone",
                    effect,
                    sign * number(&p["x"])?,
                    sign * number(&p["y"])?,
                    None,
                    zone,
                );
            }
        }
        let tower: Vec<_> = state
            .tower_upgrades
            .iter()
            .map(|a| format!("{}:{}", a.name, a.id))
            .collect();
        t[7].push(json!({"match_id":id,"round":round,"phase":"pre_combat","side":side,"tower_upgrades":serde_json::to_string(&tower)?,"global_spells":globals}));
    }
    Ok(())
}

/// Layouts omit economy-only tower actions and some commander releases.
/// Match projected points as a multiset so repeated casts stay distinct.
pub(crate) fn supplement(
    t: &mut Tables,
    id: &str,
    round: u32,
    side: usize,
    state: &tb_domain::PlayerRoundState,
) -> Result<()> {
    let (t, contexts) = t.split_at_mut(7);
    let context = contexts[0]
        .iter_mut()
        .rev()
        .take(2)
        .find(|c| c["side"] == side && c["round"] == round && c["match_id"] == id)
        .ok_or("missing side context")?;
    let actions: Vec<_> = state
        .actions
        .iter()
        .filter(|a| !a.undone && a.kind == tb_domain::ActionKind::Tower)
        .filter_map(|a| Some(format!("{}:{}", a.source_type, a.reference.as_ref()?.id)))
        .collect();
    context["tower_actions"] = json!(serde_json::to_string(&actions)?);
    let mut globals = context["global_spells"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let n = t[6]
        .iter()
        .rev()
        .take_while(|r| r["match_id"] == id && r["round"] == round)
        .count();
    let mut points: Vec<_> = t[6][t[6].len() - n..]
        .iter()
        .filter(|r| r["kind"] == "targeted_spell" && r["side"] == side)
        .map(|r| (r["effect_id"].as_i64(), r["x"].as_f64(), r["y"].as_f64()))
        .collect();
    let mut uid = n;
    for spell in &state.active_spells {
        let effect = spell.id.parse::<i32>()?;
        if let Some(at) = spell.position {
            for p in std::iter::once(&at).chain(&spell.additional_positions) {
                if let Some(i) = points
                    .iter()
                    .position(|v| *v == (Some(effect.into()), Some(p.x), Some(p.y)))
                {
                    points.swap_remove(i);
                    continue;
                }
                t[6].push(json!({"match_id":id,"round":round,"phase":"pre_combat","side":side,"effect_uid":uid,"kind":"targeted_spell","effect_source":"grbr","effect_id":effect,"x":p.x,"y":p.y,"payload":serde_json::to_string(spell)?}));
                uid += 1;
            }
        } else if let Some(i) = globals.iter().position(|v| *v == effect) {
            globals.swap_remove(i);
        } else {
            context["global_spells"]
                .as_array_mut()
                .ok_or("missing spells")?
                .push(json!(effect));
        }
    }
    Ok(())
}
