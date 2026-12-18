//! Per-round state audit for recorded 1v1 replays.
use serde_json::json;
use std::{
    fs,
    io::{self, BufRead},
};
use tb_domain::PatchData;

use crate::{error::Result, schema::hash};

fn normalized(name: &str) -> String {
    name.to_lowercase()
        .replace([' ', '-'], "_")
        .trim()
        .to_owned()
}

fn special(name: &str) -> bool {
    matches!(
        name,
        "electromagnetic_barrage"
            | "electromagnetic_cloud"
            | "electromagnetic_explosion"
            | "electromagnetic_interference"
            | "electromagnetic_shot"
            | "electromagnetic_twin"
            | "acid_attack"
            | "acidic_explosion"
            | "ignite"
            | "accumulator_shield"
            | "energy_shield"
            | "portable_shield"
            | "replicate"
    )
}

pub fn audit() -> Result<()> {
    let patch = PatchData::bundled();
    for line in io::stdin().lock().lines() {
        let bytes = fs::read(line?)?;
        let raw = tb_grbr::parse_raw_replay(&bytes, "private.grbr")?;
        let Some(build @ (2379 | 2386)) = raw.build() else {
            continue;
        };
        if raw.players.len() != 2 {
            continue;
        }
        let snapshot = tb_grbr::reconstruct(&raw, Some(patch));
        let id = hash(&bytes);
        for round in &snapshot.rounds {
            let mut spells = 0;
            let mut devices = 0;
            let mut tower_upgrades = 0;
            let mut tower_strengthen = 0;
            let mut shield_spells = 0;
            let mut shield_devices = 0;
            let mut shield_units = 0;
            let mut debuff_units = 0;
            let mut special_units = 0;
            let mut regular_tech_units = 0;
            let mut item_units = 0;
            let mut unknown_positions = 0;
            let mut units = 0;
            for state in round.players.values() {
                spells += state.active_spells.len();
                shield_spells += state
                    .active_spells
                    .iter()
                    .filter(|spell| normalized(&spell.name).contains("shield"))
                    .count();
                devices += state.devices.len();
                shield_devices += state
                    .devices
                    .iter()
                    .filter(|device| normalized(&device.name).contains("shield"))
                    .count();
                tower_upgrades += state.tower_upgrades.len();
                tower_strengthen += state
                    .tower_upgrades
                    .iter()
                    .filter(|upgrade| upgrade.id.starts_with("strengthen:"))
                    .count();
                for unit in &state.units {
                    units += 1;
                    unknown_positions += usize::from(!unit.position_known);
                    item_units += usize::from(unit.item_id.is_some());
                    let names: Vec<String> = unit
                        .tech_ids
                        .iter()
                        .map(|tech| {
                            patch
                                .tech(&unit.unit_id, tech)
                                .map_or_else(String::new, |entry| normalized(&entry.name))
                        })
                        .collect();
                    let any_special = names.iter().any(|name| special(name));
                    special_units += usize::from(any_special);
                    regular_tech_units +=
                        usize::from(names.iter().any(|name| !name.is_empty() && !special(name)));
                    shield_units += usize::from(names.iter().any(|name| name.contains("shield")));
                    debuff_units += usize::from(names.iter().any(|name| {
                        name.contains("electromagnetic")
                            || name.contains("acid")
                            || name.contains("ignite")
                    }));
                }
            }
            println!(
                "{}",
                json!({
                    "id": id,
                    "build": build,
                    "round": round.round_number,
                    "units": units,
                    "spells": spells,
                    "devices": devices,
                    "tower_upgrades": tower_upgrades,
                    "tower_strengthen": tower_strengthen,
                    "shield_spells": shield_spells,
                    "shield_devices": shield_devices,
                    "shield_units": shield_units,
                    "debuff_units": debuff_units,
                    "special_units": special_units,
                    "regular_tech_units": regular_tech_units,
                    "item_units": item_units,
                    "unknown_positions": unknown_positions,
                })
            );
        }
    }
    Ok(())
}
