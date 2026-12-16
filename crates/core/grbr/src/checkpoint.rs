//! Start-of-deployment data, kept separate from the reduced fighting board.
use crate::{
    raw::{RawPlayer, RawReplay, RawRound},
    xml::{Element, position},
};
use tb_domain::{CommanderSkillSlot, Construction, DeploymentCheckpoint, StandingZone};

fn int(e: Option<&Element>, key: &str) -> Option<i32> {
    e?.field(key)?.parse().ok()
}
fn children(e: Option<&Element>) -> impl Iterator<Item = &Element> {
    e.into_iter().flat_map(|x| &x.children)
}
fn ints(e: Option<&Element>) -> Vec<i32> {
    children(e)
        .filter_map(|x| x.value()?.parse().ok())
        .collect()
}

pub(crate) fn profile(data: Option<&Element>) -> DeploymentCheckpoint {
    DeploymentCheckpoint {
        first_round_supply: int(data, "firstRoundSupply"),
        max_round_supply: int(data, "maxRoundSupply"),
        round_supply_increase: int(data, "roundSupplyIncreaseValue"),
        loadout: children(data.and_then(|x| x.child("unitDatas")))
            .filter_map(|u| {
                Some((
                    int(Some(u), "id")?,
                    children(u.child("techs"))
                        .filter_map(|t| t.attr("data")?.parse().ok())
                        .collect(),
                ))
            })
            .collect(),
        ..Default::default()
    }
}

pub(crate) fn read(raw: &RawReplay, player: &RawPlayer, round: &RawRound) -> DeploymentCheckpoint {
    let mut out = player.profile.clone();
    out.system_seed = raw
        .battle_info
        .field("SystemSeed")
        .and_then(|v| v.parse().ok());
    out.reinforce_items = children(
        raw.match_checkpoint(round.round_number)
            .and_then(|m| m.child("reinforceItems")),
    )
    .map(|a| ints(Some(a)))
    .collect();
    let data = round.checkpoint.as_ref();
    let field = |key: &str| data.and_then(|d| d.child(key));
    out.last_round_supply = int(data, "lastRoundSupply");
    out.inventory = children(field("equipmentDatas"))
        .filter_map(|e| int(Some(e), "id"))
        .collect();
    // equipmentDatas includes fitted copies. Subtract one occurrence per slot.
    for fitted in children(field("units")).flat_map(crate::reduce::equipped_items) {
        if let Some(index) = out.inventory.iter().position(|&id| id == fitted) {
            out.inventory.remove(index);
        }
    }
    out.constructions = children(field("constructionSnapshotDatas"))
        .filter_map(|c| {
            Some(Construction {
                index: int(Some(c), "Index")?,
                id: int(Some(c), "ID")?,
                position: position(c.child("Position"))?,
                durability: ints(c.child("durability")),
            })
        })
        .collect();
    out.construction_targets = round
        .actions
        .iter()
        .filter(|a| a.source_type.ends_with("PAD_ReleaseCommanderSkill"))
        .filter_map(|a| int(Some(&a.fields), "ConstructionIndex"))
        .filter(|i| *i >= 0)
        .collect();
    out.blueprints = ints(field("bluepints"));
    out.energy_tower_skills = ints(field("energyTowerSkills"));
    out.tower_strengthen_levels = ints(field("towerStrengthenLevels"));
    out.commander_skills = children(field("commanderSkills"))
        .filter_map(|skill| {
            Some(CommanderSkillSlot {
                index: int(Some(skill), "index")?,
                id: int(Some(skill), "id")?,
                is_active: skill.field("isActive") == Some("true"),
                cooling_round: int(Some(skill), "coolingRound").unwrap_or_default(),
                get_round: int(Some(skill), "getRound"),
            })
        })
        .collect();
    for skill in children(field("commanderSkills")) {
        let Some(skill_id) = int(Some(skill), "id") else {
            continue;
        };
        for zone in children(skill.child("rangeItems")) {
            let remaining_rounds = int(Some(zone), "round").unwrap_or_default();
            let active_state = int(Some(zone), "activeState").unwrap_or_default();
            if skill_id != 800001 && (remaining_rounds <= 0 || active_state == 0) {
                continue;
            }
            out.standing_zones.push(StandingZone {
                skill_id,
                remaining_rounds,
                active_state,
                positions: children(zone.child("positions"))
                    .filter_map(|p| position(Some(p)))
                    .collect(),
                grid_info: ints(zone.child("gridInfo")),
            });
        }
    }
    out
}
