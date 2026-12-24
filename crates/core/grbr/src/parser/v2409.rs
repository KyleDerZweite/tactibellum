//! Build 2409 (Mechabellum 2.2): cumulative fight results, equipment index indirection.

use std::collections::{BTreeMap, HashMap};

use tb_domain::catalog::{RANDOM_EQUIPMENT_OFFICER, officer_equipment};
use tb_domain::{FightResult, PatchData};

use crate::error::ReplayError;
use crate::parser::VersionFormat;
use crate::parser::common;
use crate::raw::{RawPlayer, RawReplay, RawRound};
use crate::xml::{Element, index};

pub(super) fn parse(
    root: Element,
    file_name: &str,
    version: String,
    format: VersionFormat,
) -> Result<RawReplay, ReplayError> {
    let mut raw = common::parse(root, file_name, version, format)?;
    normalize(&mut raw);
    Ok(raw)
}

/// Cumulative results on round record `r` cover fights `1..=r-1`; the final round result is
/// stored by the game in the match-end standings (`teamRanks` of the last match checkpoint).
pub(super) fn fight_results(raw: &RawReplay, player: &RawPlayer) -> Vec<Option<FightResult>> {
    let Some(last) = player.last_round() else {
        return Vec::new();
    };
    if last == 0 {
        return Vec::new();
    }
    let listed = round_result_strings(player, last);
    if listed.len() >= last as usize {
        return listed
            .into_iter()
            .take(last as usize)
            .map(|value| FightResult::from_replay(&value))
            .collect();
    }
    let mut results: Vec<Option<FightResult>> = listed
        .into_iter()
        .map(|value| FightResult::from_replay(&value))
        .collect();
    if !crate::outcome::conceded_during_deployment(player) {
        results.push(final_result(raw, player));
    }
    results
}

fn round_result_strings(player: &RawPlayer, round: u32) -> Vec<String> {
    player
        .round(round)
        .and_then(|r| r.checkpoint.as_ref()?.child("roundFightResult"))
        .map(|list| {
            list.children_named("FightResultType")
                .map(|entry| entry.text.trim().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Final match result from the last checkpoint's team ranking: the first ranked team won.
fn final_result(raw: &RawReplay, player: &RawPlayer) -> Option<FightResult> {
    let checkpoint = raw.last_match_checkpoint()?;
    let winner = checkpoint
        .child("teamRanks")?
        .children_named("int")
        .next()?
        .value()?;
    let won = match player.team.as_deref() {
        Some(team) => team == winner,
        None => player.index.to_string() == winner,
    };
    Some(if won {
        FightResult::Win
    } else {
        FightResult::Lose
    })
}

/// `EquipmentData.index` is the stable reference key; array position is not semantic.
pub(super) fn equipment_map(checkpoint: Option<&Element>) -> BTreeMap<u64, i32> {
    let mut map = BTreeMap::new();
    let Some(data) = checkpoint.and_then(|c| c.child("equipmentDatas")) else {
        return map;
    };
    for entry in data.children_named("EquipmentData") {
        let Some(slot) = index(entry.field("index")) else {
            continue;
        };
        let Some(id) = entry.field("id").and_then(|v| v.parse::<i32>().ok()) else {
            continue;
        };
        map.insert(slot, id);
    }
    map
}

/// Items handed out during `round`, keyed by the index the game allocates.
///
/// A replay's last round has no following checkpoint to look them up in. Indices continue at
/// the checkpoint's `equipmentIndex`: first the officers' round-opening items, then the
/// reinforcement card. The random item of Basic Equipment Specialist takes an index, but only
/// the player's random stream determines its ID, so that index stays unresolved.
fn granted_equipment(round: &RawRound) -> BTreeMap<u64, i32> {
    let mut granted = BTreeMap::new();
    let Some(checkpoint) = round.checkpoint.as_ref() else {
        return granted;
    };
    let Some(mut next) = index(checkpoint.field("equipmentIndex")) else {
        return granted;
    };
    next += checkpoint
        .child("officers")
        .into_iter()
        .flat_map(|officers| officers.values("int"))
        .filter(|id| *id == RANDOM_EQUIPMENT_OFFICER)
        .count() as u64;
    for action in &round.actions {
        if crate::reduce::action_type(&action.source_type) != "PAD_ChooseReinforceItem" {
            continue;
        }
        let Some(card) = action.fields.field("ID") else {
            continue;
        };
        let grant = officer_equipment(card).or_else(|| {
            PatchData::bundled()
                .items
                .contains_key(card)
                .then(|| card.parse().ok())?
                .map(|item| (item, 1))
        });
        if let Some((item, copies)) = grant {
            for _ in 0..copies {
                granted.insert(next, item);
                next += 1;
            }
        }
    }
    granted
}

pub(super) fn equipped_items(data: &Element, equipment: &BTreeMap<u64, i32>) -> Vec<i32> {
    data.child("equipments")
        .into_iter()
        .flat_map(|x| x.children_named("equipment"))
        .filter_map(|entry| {
            let value = entry.attr("data")?.trim();
            let slot = value.parse::<u64>().ok()?;
            if let Some(id) = equipment.get(&slot) {
                return (*id > 0).then_some(*id);
            }
            if slot == 0 {
                return None;
            }
            i32::try_from(slot).ok().filter(|id| *id > 0)
        })
        .collect()
}

pub(super) fn use_equipment_id(
    fields: &Element,
    current: &BTreeMap<u64, i32>,
    next: &BTreeMap<u64, i32>,
) -> Option<String> {
    if let Some(id) = fields.field("EquipmentID") {
        return Some(id.to_owned());
    }
    let raw = fields.field("EIDX")?;
    let slot = index(Some(raw));
    let resolved = slot.and_then(|slot| next.get(&slot).or_else(|| current.get(&slot)));
    Some(match (slot, resolved) {
        (Some(_), Some(id)) => id.to_string(),
        (Some(slot), None) => format!("eidx:{slot}"),
        (None, _) => format!("eidx:{}", raw.trim()),
    })
}

fn normalize(raw: &mut RawReplay) {
    normalize_fight_results(raw);
    normalize_players_equipment(raw);
    normalize_report_equipment(raw);
}

fn normalize_fight_results(raw: &mut RawReplay) {
    let results: Vec<Vec<String>> = raw
        .players
        .iter()
        .map(|player| {
            fight_results(raw, player)
                .into_iter()
                .map(|result| match result {
                    Some(FightResult::Win) => "Win".to_owned(),
                    Some(FightResult::Lose) => "Lose".to_owned(),
                    Some(FightResult::Draw) => "Deuce".to_owned(),
                    None => String::new(),
                })
                .filter(|value| !value.is_empty())
                .collect()
        })
        .collect();
    for (player, results) in raw.players.iter_mut().zip(results) {
        let list = Element {
            name: "roundFightResult".to_owned(),
            children: results
                .into_iter()
                .map(|value| Element::leaf("FightResultType", &value))
                .collect(),
            ..Element::default()
        };
        for round in &mut player.rounds {
            if let Some(checkpoint) = round.checkpoint.as_mut() {
                checkpoint.set_child(list.clone());
            }
        }
    }
}

fn rewrite_unit_equipment(units: &mut Element, equipment: &BTreeMap<u64, i32>) {
    for unit in units
        .children
        .iter_mut()
        .filter(|child| child.name == "NewUnitData")
    {
        let Some(equipments) = unit.child_mut("equipments") else {
            continue;
        };
        for entry in equipments
            .children
            .iter_mut()
            .filter(|child| child.name == "equipment")
        {
            let Some(raw) = entry.attr("data").map(str::to_owned) else {
                continue;
            };
            let Some(slot) = raw.trim().parse::<u64>().ok() else {
                continue;
            };
            let replacement = equipment.get(&slot).map(|id| id.to_string()).unwrap_or(raw);
            if let Some(attribute) = entry.attributes.iter_mut().find(|(key, _)| key == "data") {
                attribute.1 = replacement;
            }
        }
    }
}

fn normalize_players_equipment(raw: &mut RawReplay) {
    for player in &mut raw.players {
        let maps: HashMap<u32, BTreeMap<u64, i32>> = player
            .rounds
            .iter()
            .map(|round| (round.round_number, equipment_map(round.checkpoint.as_ref())))
            .collect();
        for round in &mut player.rounds {
            let current = maps.get(&round.round_number).cloned().unwrap_or_default();
            let next = maps
                .get(&(round.round_number + 1))
                .cloned()
                .unwrap_or_default();
            if let Some(checkpoint) = round.checkpoint.as_mut()
                && let Some(units) = checkpoint.child_mut("units")
            {
                rewrite_unit_equipment(units, &current);
            }
            // Recorded maps win. Grants only fill indices no checkpoint lists.
            let mut current = current;
            for (slot, id) in granted_equipment(round) {
                current.entry(slot).or_insert(id);
            }
            for action in &mut round.actions {
                if crate::reduce::action_type(&action.source_type) != "PAD_UseEquipment" {
                    continue;
                }
                if action.fields.field("EquipmentID").is_some() {
                    continue;
                }
                if let Some(id) = use_equipment_id(&action.fields, &current, &next) {
                    action.fields.set_child(Element::leaf("EquipmentID", &id));
                }
            }
        }
    }
}

fn normalize_report_equipment(raw: &mut RawReplay) {
    let maps: HashMap<usize, HashMap<u32, BTreeMap<u64, i32>>> = raw
        .players
        .iter()
        .map(|player| {
            (
                player.index,
                player
                    .rounds
                    .iter()
                    .map(|round| (round.round_number, equipment_map(round.checkpoint.as_ref())))
                    .collect(),
            )
        })
        .collect();
    for checkpoint in &mut raw.match_checkpoints {
        let round = checkpoint.round_number;
        let Some(reports) = checkpoint
            .fields
            .child_mut("lastFightResult")
            .and_then(|result| result.child_mut("Reports"))
        else {
            continue;
        };
        for (index, report) in reports
            .children
            .iter_mut()
            .filter(|child| child.name == "FightReport")
            .enumerate()
        {
            let Some(equipment) = maps
                .get(&index)
                .and_then(|player_maps| player_maps.get(&round))
            else {
                continue;
            };
            if let Some(units) = report.child_mut("unitDatas") {
                rewrite_unit_equipment(units, equipment);
            }
        }
    }
}
