//! Counterfactual boards have their own content IDs. Split on parent_match_id.
use serde_json::{Value as V, json};
#[cfg(feature = "offline")]
use std::{
    fs,
    io::{self, BufRead},
    path::Path,
};
use tb_domain::PatchData;

use crate::{effects, error::Result, schema::Tables};

fn array(v: &V) -> Result<&[V]> {
    Ok(v.as_array().ok_or("expected array")?)
}
pub(crate) fn number(v: &V) -> Result<f64> {
    v.as_f64().ok_or_else(|| "missing numeric stat".into())
}

fn stats(row: &mut V, members: &[V]) -> Result<()> {
    let first = members.first().ok_or("empty formation")?;
    let mut hp = 0.;
    let mut dps = 0.;
    let mut splash: f64 = 0.;
    let mut range: f64 = 0.;
    let mut air = false;
    let mut ground = false;
    for m in members {
        hp += number(&m["life"]["maximum"])?;
        for skill in array(&m["skills"])? {
            if skill["enabled"] != true {
                continue;
            }
            air |= skill["targets"]["air"] == true;
            ground |= skill["targets"]["ground"] == true;
            range = range.max(skill["attack_range"].as_f64().unwrap_or_default());
            splash = splash.max(skill["splash_radius"].as_f64().unwrap_or_default());
            if let Some(interval) = skill["attack_interval"].as_f64().filter(|v| *v > 0.) {
                dps += number(&skill["attack_damage"])? / interval;
            }
        }
    }
    row["eff_total_hp"] = json!(hp);
    row["eff_unit_hp"] = json!(hp / members.len() as f64);
    row["model_count"] = json!(members.len());
    row["eff_dps"] = json!(dps);
    row["eff_range"] = json!(range);
    row["eff_splash_radius"] = json!(splash);
    row["eff_speed"] = first["move_speed"].clone();
    row["is_air"] = json!(first["domain"] == "air");
    row["can_hit_air"] = json!(air);
    row["can_hit_ground"] = json!(ground);
    Ok(())
}

// Bit order is stable across unit types, unlike the per-type tech mask.
fn special_flags(techs: &V) -> u64 {
    let mut flags = 0;
    for name in techs.as_array().into_iter().flatten().filter_map(V::as_str) {
        flags |= match name {
            "electromagnetic_barrage"
            | "electromagnetic_armor"
            | "electromagnetic_cloud"
            | "electromagnetic_explosion"
            | "electromagnetic_interference"
            | "electromagnetic_shot"
            | "electromagnetic_twin" => 1,
            "acid_attack" | "acidic_explosion" => 2,
            "ignite" => 4,
            "accumulator_shield" | "energy_shield" | "portable_shield" => 8,
            "replicate" => 16,
            _ => 0,
        };
    }
    flags
}

fn squad(
    id: &str,
    round: u32,
    side: usize,
    officer: Option<i32>,
    u: &tb_domain::BoardUnit,
    preview: &V,
    layout: &V,
) -> Result<(i32, i32, f64, V)> {
    let key = ["blue", "red"][side];
    let idx = u.instance_id.parse::<i32>()?;
    let uid = idx
        .checked_mul(2)
        .and_then(|n| n.checked_add(side as i32))
        .ok_or("squad id overflow")?;
    let obj = array(&preview["objects"])?
        .iter()
        .find(|o| o["kind"] == "formation" && o["side"] == key && o["index"] == idx)
        .ok_or("missing formation")?;
    let patch = PatchData::bundled();
    let def = patch.unit(&u.unit_id).ok_or("missing catalog unit")?;
    let rotated = u.orientation == Some(90.);
    let (w, h) = (def.footprint.width, def.footprint.height);
    let value = tb_analysis::metrics::unit_value(u, patch);
    let mask = def
        .techs
        .keys()
        .take(64)
        .enumerate()
        .fold(0u64, |m, (i, k)| {
            if u.tech_ids.contains(k) {
                m | (1 << i)
            } else {
                m
            }
        });
    let mut row = json!({
    "match_id":id,
    "round":round,
    "phase":"pre_combat",
    "side":side,
    "squad_uid":uid,
    "unit_id":u.unit_id.parse::<i32>()?,
    "level":u.level,
    "x":u.x,
    "y":u.y,
    "orientation":if rotated{90}else{0},
    "rotated":rotated,
    "position_known":u.position_known,
    "tech_mask":mask,
    "special_flag_mask":special_flags(&layout[key]["techs"][obj["name"].as_str().ok_or("formation name")?]),
    "item_ids":u.item_ids,"sell_supply":u.sell_supply,
    "officer_id":officer,
    "supply_value":value.round() as i32,
    "footprint_w":if rotated{h}else{w},
    "footprint_h":if rotated{w}else{h}
    });
    stats(&mut row, array(&obj["members"])?)?;

    Ok((idx, uid, value, row))
}

pub(crate) fn recorded(id: &str, layout: &tb_combat::Deployment, t: &mut Tables) -> Result<Vec<V>> {
    let preview = layout.preview()?;
    let board = layout.snapshot()?;
    let wire = serde_json::to_value(layout)?;
    let mut rows = Vec::new();
    for (side, key) in ["blue", "red"].into_iter().enumerate() {
        let player = &board.players[key];
        let officer = player
            .specialist_id
            .as_ref()
            .and_then(|s| s.parse::<i32>().ok());
        for u in &player.units {
            rows.push(squad(id, board.round_number, side, officer, u, &preview, &wire)?.3);
        }
    }
    effects::append(t, id, &board, &wire, &preview)?;
    Ok(rows)
}

#[cfg(feature = "offline")]
use crate::{
    corpus,
    schema::{hash, meta, outcome},
};
#[cfg(feature = "offline")]
fn append(t: &mut Tables, r: &V, labels: &V) -> Result<()> {
    if r["engine"] != tb_combat::REVISION || r["schema"] != 2 || r["index"] != labels["index"] {
        return Err("incompatible board or labels".into());
    }
    let layout: tb_combat::Deployment = serde_json::from_value(r["layout"].clone())?;
    let preview = layout.preview()?;
    let board = layout.snapshot()?;
    let round = board.round_number;
    let core = json!({"layout":r["layout"],"battle":r["battle"],"index":r["index"],"plays":r["plays"],"source_build":r["source_build"],"event":r["event"]});
    let id = hash(&serde_json::to_vec(&core)?);
    let evaluator = format!("mechcore_{}", tb_combat::REVISION);
    let mut m = meta(&id, tb_combat::simulator_build(), "counterfactual");
    m["parent_match_id"] = json!(hash(
        r["battle"].as_str().ok_or("missing battle")?.as_bytes()
    ));
    m["source_build"] = r["source_build"].clone();
    m["event"] = r["event"].clone();
    m["variant_id"] = r["index"].clone();
    m["match_seed"] = r["layout"]["seed"].clone();
    m["mode"] = json!("1v1");
    m["total_rounds"] = json!(1);
    let mut remaining = [0.; 2];
    let mut result = outcome(
        &id,
        round,
        &evaluator,
        r["damage"][1].as_i64().ok_or("red damage")?
            - r["damage"][0].as_i64().ok_or("blue damage")?,
    );
    for (side, key) in ["blue", "red"].into_iter().enumerate() {
        let player = &board.players[key];
        let officer = player
            .specialist_id
            .as_ref()
            .and_then(|s| s.parse::<i32>().ok());
        m[format!("{key}_specialist_id")] = json!(officer);
        if labels["outcome"][key]["core_damage"] != r["damage"][side] {
            return Err("damage mismatch".into());
        }
        for u in &player.units {
            let (idx, uid, value, row) =
                squad(&id, round, side, officer, u, &preview, &r["layout"])?;
            let end = array(&labels["outcome"][key]["units"])?
                .iter()
                .find(|o| o["index"] == idx)
                .ok_or("missing squad outcome")?;
            let alive = number(&end["alive"])?;
            let count = number(&row["model_count"])?;
            remaining[side] += value * (alive / count).min(1.);
            let max = number(&end["max_hp"])?;
            let ratio = if max > 0. {
                Some(number(&end["hp"])? / max)
            } else {
                None
            };
            t[3].push(row);
            t[5].push(json!({
            "match_id":id,
            "round":round,
            "evaluator":evaluator,
            "squad_uid":uid,
            "survived":alive>0.,
            "remaining_hp_ratio":ratio,
            "damage_dealt":end["damage"],
            "kills":end["kills"]
            }));
        }
    }
    let mut destroyed = 0u8;
    for (side, key) in ["blue", "red"].iter().enumerate() {
        for tower in array(&labels["outcome"][*key]["towers"])? {
            let offset = match tower["name"].as_str() {
                Some("energy_tower") => 0,
                Some("research_center") => 1,
                _ => return Err("unknown tower".into()),
            };
            if tower["alive"] == false {
                destroyed |= 1 << (side * 2 + offset);
            }
        }
    }
    result["towers_destroyed_mask"] = json!(destroyed);
    result["blue_remaining_value"] = json!(remaining[0].round() as i32);
    result["red_remaining_value"] = json!(remaining[1].round() as i32);
    effects::append(t, &id, &board, &r["layout"], &preview)?;
    t[0].push(m);
    t[4].push(result);
    t[2].push(
        json!({"match_id":id,"key":"deployment","value":hex::encode(serde_json::to_vec(&core)?)}),
    );
    Ok(())
}

#[cfg(feature = "offline")]
pub fn export(labels: &Path, out: &Path, overwrite: bool) -> Result<()> {
    let mut results = io::BufReader::new(fs::File::open(labels)?).lines();
    let mut staging = corpus::Staging::new(out, overwrite)?;
    let mut t = Tables::default();
    for line in io::stdin().lock().lines() {
        let row: V = serde_json::from_str(&line?)?;
        let label: V = serde_json::from_str(&results.next().ok_or("short label stream")??)?;
        append(&mut t, &row, &label).map_err(|e| format!("variant {}: {e}", row["index"]))?;
        if t[0].len() == 1000 {
            corpus::annotate(&mut t, "counterfactual", tb_combat::simulator_build());
            staging.add(&t)?;
            t = Tables::default();
        }
    }
    if results.next().is_some() {
        return Err("extra labels".into());
    }
    if !t[0].is_empty() {
        corpus::annotate(&mut t, "counterfactual", tb_combat::simulator_build());
        staging.add(&t)?;
    }
    staging.finish()
}

#[cfg(feature = "offline")]
#[test]
fn preview_and_expanded_labels_join_by_side_and_index() -> Result<()> {
    let layout: tb_combat::Deployment =
        serde_json::from_str(include_str!("../../../../fixtures/fight-2409.json"))?;
    let mut labels = tb_combat::research_labels(&layout)?;
    labels["index"] = json!(0);
    let r = json!({"engine":tb_combat::REVISION,"schema":2,"index":0,"battle":"fixture","damage":[338,0],"layout":layout});
    let mut t = Tables::default();
    append(&mut t, &r, &labels)?;
    assert!(!t[3].is_empty());
    assert_eq!(t[3].len(), t[5].len());
    assert_eq!(t[4][0]["hp_delta"], -338);
    for (unit, end) in t[3].iter().zip(&t[5]) {
        assert_eq!(unit["squad_uid"], end["squad_uid"]);
        assert!(number(&unit["eff_total_hp"])? > 0.);
        assert!(end["survived"].is_boolean());
    }
    Ok(())
}
