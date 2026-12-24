//! Adapters between Tactibellum's [`tb_domain::RoundSnapshot`] and pinned
//! `mechcore-document` [`mechcore_document::Layout`] documents.
//!
//! # Coordinate conventions
//!
//! - [`tb_domain::RoundSnapshot`] stores positions in **world** coordinates
//!   (replay metres, x east, y north): blue's main deployment half is `y < 0`
//!   and red's main deployment half is `y > 0`.
//! - [`mechcore_document::Layout`] stores each side's positions in that side's
//!   **local** frame: blue uses world coordinates directly `(x, y)`, while red's
//!   frame is rotated 180 degrees `(-x, -y)` so both sides have their own main
//!   half at `y in [-310, -10]`.
//!
//! All spatial fields (`units`, `constructions`, `contraptions`, and
//! `battle_skills` positions) are transformed accordingly on conversion.
//!
//! # Tower ordering
//!
//! `tb_domain::PlayerRoundState::tower_upgrades` records `strengthen:<index>`
//! using the replay's native tower index (`0 = EnergyTower, 1 = ResearchCenter`
//! on blue; `0 = ResearchCenter, 1 = EnergyTower` on red).
//! `mechcore_document::Side::tower_strengthen_levels` always uses document order
//! (`[energy_tower, research_center]`) on both sides.
//!
//! # Documented omissions and lossy mappings
//!
//! ## `from_snapshot` (`RoundSnapshot` -> `Layout`)
//!
//! - **Unit experience (`exp`)**: `tb_domain::BoardUnit` does not record XP bars;
//!   `UnitPlacement::exp` is left `None` (0 XP within the unit's level).
//! - **Travelling & round-opening records**: only new flankers are inferred to be travelling.
//!   `record_position` and `record_rotated` are not tracked in `BoardUnit` and
//!   are left `None`, so a squad moved between the flanks fights as if it had not travelled.
//! - **Recovered delivered squads**: `Side::recovered` is always empty.
//! - **Structures from prior rounds**: constructions, tower levels, standing
//!   shields and standing oil come from the round's checkpoint. Snapshots
//!   without a checkpoint carry only this round's actions.
//! - **Non-fight-visible tower skills**: Energy tower skills outside
//!   `FIGHT_VISIBLE_ENERGY_TOWER_SKILLS` (such as supply/discount skills) are
//!   omitted because `Layout` only models fight-visible effects.
//! - **Sub-metre coordinates & non-90° orientations**: `f64` coordinates are
//!   rounded to `i32` metres; `orientation` is mapped to `rotated: Some(true)`
//!   when within 45° of 90° (mod 180°) and `None` otherwise.
//! - **Replay economy & metadata**: supply, unlocked units, removed units,
//!   actions, reactor HP, and round outcomes have no representation in `Layout`.
//!
//! ## `to_snapshot` (`Layout` -> `RoundSnapshot`)
//!
//! - **Unit experience, travelling, record_position/rotated, recovered**:
//!   omitted because `BoardUnit` / `PlayerRoundState` has no corresponding fields.
//! - **Device display names**: numeric device IDs are resolved through the
//!   pinned catalog; unknown device names are preserved verbatim as IDs.
//! - **Standing battle skills**: retained Sticky Oil Bomb areas and Shield
//!   Airdrop centers are omitted; `active_spells` receives only releases.
//! - **Economy, actions, reactor HP, outcome**: zeroed / `None` / empty in the
//!   synthesized `RoundSnapshot`.

use std::collections::{BTreeMap, BTreeSet};

use mechcore_document::economy::Economy;
use mechcore_document::{
    BattleSkillEntry, BattleSkillRelease, CompiledCatalog, ContraptionPlacement, DocumentKind,
    Layout, MAX_TOWER_STRENGTHEN_LEVEL, Position as LayoutPosition, Side, StaticPlacement,
    TOWER_COUNT, UnitPlacement, UnitSource,
};
use tb_domain::{
    ActionRef, BoardUnit, PlayerRoundState, Position as DomainPosition, RoundSnapshot, UnitStatus,
};

/// Adapts a reconstructed [`tb_domain::RoundSnapshot`] into a pinned
/// `mechcore-document` [`Layout`] for detailed 1v1 combat simulation.
///
/// `blue` and `red` are the player IDs in `round.players` to bind to the blue
/// (south, `y < 0`) and red (north, `y > 0`) sides respectively.
///
/// # Errors
///
/// Returns an error if either player is missing, a unit has an unknown position
/// or invalid level/ID, a coordinate is non-finite or out of `i32` range, or an
/// officer/tech/equipment/device/spell ID cannot be mapped to the pinned build.
pub(crate) fn from_snapshot(
    round: &RoundSnapshot,
    blue: &str,
    red: &str,
    map_id: Option<i32>,
) -> Result<Layout, String> {
    let blue_state = round.players.get(blue).ok_or_else(|| {
        format!(
            "blue player {blue:?} not found in round {}",
            round.round_number
        )
    })?;
    let red_state = round.players.get(red).ok_or_else(|| {
        format!(
            "red player {red:?} not found in round {}",
            round.round_number
        )
    })?;

    let round_num = i32::try_from(round.round_number)
        .map_err(|_| format!("round number {} out of i32 range", round.round_number))?;

    Ok(Layout {
        kind: DocumentKind::Layout,
        game_build: mechcore_document::game_build().to_owned(),
        map_id,
        // Standalone snapshots lack RNG state. Callers with a replay override this seed.
        seed: Some(1),
        round: round_num,
        blue: side_from_player(blue_state, false)?,
        red: side_from_player(red_state, true)?,
    })
}

/// Converts a [`mechcore_document::Layout`] into a [`tb_domain::RoundSnapshot`]
/// with player IDs `"blue"` and `"red"` for snapshot comparison.
///
/// # Errors
///
/// Returns an error if `layout.round` is negative, a unit type name cannot be
/// resolved in the pinned catalog, or a unit level is out of `u8` range.
pub(crate) fn to_snapshot(layout: &Layout) -> Result<RoundSnapshot, String> {
    let round_number = u32::try_from(layout.round)
        .map_err(|_| format!("layout round {} cannot be negative", layout.round))?;

    let mut players = BTreeMap::new();
    players.insert(
        "blue".to_owned(),
        player_from_side(&layout.blue, "blue", false)?,
    );
    players.insert(
        "red".to_owned(),
        player_from_side(&layout.red, "red", true)?,
    );

    Ok(RoundSnapshot {
        round_number,
        players,
        outcome: None,
    })
}

fn world_to_local(x: f64, y: f64, is_red: bool) -> Result<LayoutPosition, String> {
    if !x.is_finite() || !y.is_finite() {
        return Err(format!("non-finite coordinate ({x}, {y})"));
    }
    let rx = x.round();
    let ry = y.round();
    if rx < f64::from(i32::MIN + 1)
        || rx > f64::from(i32::MAX)
        || ry < f64::from(i32::MIN + 1)
        || ry > f64::from(i32::MAX)
    {
        return Err(format!("coordinate ({x}, {y}) out of i32 range"));
    }
    let ix = rx as i32;
    let iy = ry as i32;
    if is_red {
        Ok(LayoutPosition { x: -ix, y: -iy })
    } else {
        Ok(LayoutPosition { x: ix, y: iy })
    }
}

fn local_to_world(pos: LayoutPosition, is_red: bool) -> DomainPosition {
    if is_red {
        DomainPosition {
            x: f64::from(-pos.x),
            y: f64::from(-pos.y),
        }
    } else {
        DomainPosition {
            x: f64::from(pos.x),
            y: f64::from(pos.y),
        }
    }
}

fn is_rotated(orientation: Option<f64>) -> bool {
    orientation.is_some_and(|deg| deg.is_finite() && (deg.rem_euclid(180.0) - 90.0).abs() < 45.0)
}

fn parse_i32_id(raw: &str, label: &str) -> Result<i32, String> {
    raw.trim()
        .parse::<i32>()
        .map_err(|_| format!("invalid {label} ID {raw:?}"))
}

fn side_from_player(player: &PlayerRoundState, is_red: bool) -> Result<Side, String> {
    let side_name = if is_red { "red" } else { "blue" };

    // Officers and chain blueprints.
    let mut raw_officers: Vec<i32> = Vec::new();
    for id in &player.active_officer_ids {
        raw_officers.push(parse_i32_id(id, "officer")?);
    }
    if let Some(spec) = &player.specialist_id {
        let spec_id = parse_i32_id(spec, "specialist")?;
        if !raw_officers.contains(&spec_id) {
            raw_officers.push(spec_id);
        }
    }

    let mut officers: Vec<i32> = Vec::new();
    let mut blueprints: BTreeSet<i32> = BTreeSet::new();
    for officer_id in raw_officers {
        if let Some(bp_id) = mechcore_document::chain_blueprint(officer_id) {
            blueprints.insert(bp_id);
        } else {
            officers.push(officer_id);
        }
    }
    officers.sort_unstable();

    // Tower upgrades: strengthen levels, fight-visible energy tower skills, blueprints.
    // The checkpoint holds the levels of earlier rounds, the actions add this round's.
    let mut native_tower_levels = [0i32; TOWER_COUNT];
    for (level, &standing) in native_tower_levels
        .iter_mut()
        .zip(&player.checkpoint.tower_strengthen_levels)
    {
        *level = standing.clamp(0, MAX_TOWER_STRENGTHEN_LEVEL);
    }
    let mut energy_tower_skills: BTreeSet<i32> = BTreeSet::new();
    for upgrade in &player.tower_upgrades {
        if let Some(rest) = upgrade.id.strip_prefix("strengthen:") {
            let idx = rest.trim().parse::<usize>().map_err(|_| {
                format!(
                    "side {side_name}: invalid tower strengthen index {:?}",
                    upgrade.id
                )
            })?;
            if idx >= TOWER_COUNT {
                return Err(format!(
                    "side {side_name}: tower strengthen index {idx} out of range (0..{TOWER_COUNT})"
                ));
            }
            native_tower_levels[idx] =
                (native_tower_levels[idx] + 1).min(MAX_TOWER_STRENGTHEN_LEVEL);
        } else if let Ok(id) = upgrade.id.trim().parse::<i32>() {
            // Tower skills and blueprints share numeric IDs (4 and 5).
            let blueprint = upgrade.name.starts_with("blueprint:")
                || tb_domain::PatchData::bundled()
                    .blueprints
                    .get(&upgrade.id)
                    .is_some_and(|entry| entry.name == upgrade.name);
            if blueprint && mechcore_document::chain_officer(id).is_some() {
                blueprints.insert(id);
            } else if !blueprint
                && CompiledCatalog::with_current(|c| c.is_fight_visible_energy_tower_skill(id))
            {
                energy_tower_skills.insert(id);
            }
        }
    }

    let economy = Economy::embedded()?;
    for predecessor in blueprints
        .iter()
        .filter_map(|&id| economy.blueprint_predecessor(id))
        .collect::<Vec<_>>()
    {
        blueprints.remove(&predecessor);
    }
    let doc_tower_levels = if is_red {
        [native_tower_levels[1], native_tower_levels[0]]
    } else {
        native_tower_levels
    };
    let tower_strengthen_levels = if doc_tower_levels.iter().all(|&lvl| lvl == 0) {
        Vec::new()
    } else {
        doc_tower_levels.to_vec()
    };

    // Units and their technologies.
    let mut techs: BTreeSet<i32> = BTreeSet::new();
    let mut used_indices: BTreeSet<i32> = BTreeSet::new();
    let mut units: Vec<UnitPlacement> = Vec::with_capacity(player.units.len());

    for unit in &player.units {
        if !unit.position_known {
            return Err(format!(
                "side {side_name}: unit {} ({}) has unknown position",
                unit.instance_id, unit.unit_id
            ));
        }
        let unit_id = parse_i32_id(&unit.unit_id, "unit")?;
        let (type_name, _) = mechcore_document::unit_type_from_id(unit_id).ok_or_else(|| {
            format!(
                "side {side_name}: unknown unit ID {unit_id} (instance {})",
                unit.instance_id
            )
        })?;

        if !(1..=9).contains(&unit.level) {
            return Err(format!(
                "side {side_name}: unit {type_name} ({}) level {} must be 1..=9",
                unit.instance_id, unit.level
            ));
        }

        let index = match unit.instance_id.trim().parse::<i32>() {
            Ok(idx) if idx >= 0 && !used_indices.contains(&idx) => idx,
            _ => (0i32..)
                .find(|candidate| !used_indices.contains(candidate))
                .ok_or_else(|| format!("side {side_name}: exhausted unit indices"))?,
        };
        used_indices.insert(index);

        let position = world_to_local(unit.x, unit.y, is_red)?;
        let rotated = is_rotated(unit.orientation).then_some(true);

        let mut equipments = unit.item_ids.clone();
        if equipments.is_empty()
            && let Some(item_raw) = &unit.item_id
        {
            let item_id = parse_i32_id(item_raw, "equipment")?;
            if item_id > 0 {
                equipments.push(item_id);
            }
        }

        for tech_raw in &unit.tech_ids {
            techs.insert(parse_i32_id(tech_raw, "technology")?);
        }

        let source = match unit.status {
            UnitStatus::New => UnitSource::Joined,
            UnitStatus::Existing
            | UnitStatus::Moved
            | UnitStatus::Upgraded
            | UnitStatus::Teched => UnitSource::Legacy,
        };

        units.push(UnitPlacement {
            type_name,
            index,
            position,
            record_position: None,
            record_rotated: None,
            level: (unit.level != 1).then_some(i32::from(unit.level)),
            exp: None,
            rotated,
            equipments,
            travelling: (source == UnitSource::Joined
                && mechcore_document::Region::of(position).is_flank())
            .then_some(true),
            source,
        });
    }
    units.sort_by_key(|u| u.index);
    // Recovered squads can occupy late slots despite being carried over.
    // Preserve valid indices and only renumber when the allocator requires it.
    if units
        .windows(2)
        .any(|pair| pair[0].source == UnitSource::Joined && pair[1].source == UnitSource::Legacy)
    {
        units.sort_by_key(|unit| unit.source == UnitSource::Joined);
        for (index, unit) in units.iter_mut().enumerate() {
            unit.index = i32::try_from(index).map_err(|_| "too many units")?;
        }
    }

    // Devices -> contraptions or constructions.
    let mut constructions: Vec<StaticPlacement> = Vec::new();
    let mut contraptions: Vec<ContraptionPlacement> = Vec::new();
    for (idx, device) in player.devices.iter().enumerate() {
        let pos = device.position.ok_or_else(|| {
            format!(
                "side {side_name}: device {:?} is missing a position",
                device.id
            )
        })?;
        let local_pos = world_to_local(pos.x, pos.y, is_red)?;
        let placement_index = i32::try_from(idx)
            .map_err(|_| format!("side {side_name}: device index {idx} out of i32 range"))?;
        let device_id = parse_i32_id(&device.id, "device")?;
        if let Some(type_name) = mechcore_document::contraption_type_from_id(device_id) {
            contraptions.push(ContraptionPlacement {
                type_name,
                index: placement_index,
                position: local_pos,
            });
        } else if let Some((type_name, _)) = mechcore_document::construction_type_from_id(device_id)
        {
            constructions.push(StaticPlacement {
                type_name,
                index: placement_index,
                position: local_pos,
            });
        } else {
            return Err(format!("side {side_name}: unknown device ID {device_id}"));
        }
    }

    for construction in player.standing_constructions() {
        let (type_name, _) = mechcore_document::construction_type_from_id(construction.id)
            .ok_or_else(|| {
                format!(
                    "side {side_name}: unknown construction ID {}",
                    construction.id
                )
            })?;
        constructions.push(StaticPlacement {
            type_name,
            index: construction.index,
            position: world_to_local(construction.position.x, construction.position.y, is_red)?,
        });
    }

    // Objects left by earlier rounds, then this round's releases -> battle skills.
    let mut battle_skills: Vec<BattleSkillEntry> = Vec::with_capacity(player.active_spells.len());
    for zone in &player.checkpoint.standing_zones {
        let positions = zone
            .positions
            .iter()
            .map(|pos| world_to_local(pos.x, pos.y, is_red))
            .collect::<Result<Vec<_>, _>>()?;
        let entry = crate::standing::standing(zone, positions, is_red)
            .map_err(|error| format!("side {side_name}: {error}"))?;
        battle_skills.extend(entry.map(BattleSkillEntry::Standing));
    }
    for spell in &player.active_spells {
        let skill_id = parse_i32_id(&spell.id, "battle skill")?;
        // Intensive Training fills the experience bar during deployment.
        // Any subsequent level-up is already reflected in BoardUnit.level.
        if skill_id == 1_100_001 {
            continue;
        }
        let type_name = mechcore_document::battle_skill_type_from_id(skill_id)
            .ok_or_else(|| format!("side {side_name}: unknown battle skill ID {skill_id}"))?;
        let positions = spell
            .position
            .iter()
            .chain(&spell.additional_positions)
            .map(|pos| world_to_local(pos.x, pos.y, is_red))
            .collect::<Result<Vec<_>, _>>()?;
        battle_skills.push(BattleSkillEntry::Release(BattleSkillRelease {
            type_name,
            positions,
        }));
    }

    Ok(Side {
        officers,
        techs: techs.into_iter().collect(),
        blueprints: blueprints.into_iter().collect(),
        energy_tower_skills: energy_tower_skills.into_iter().collect(),
        tower_strengthen_levels,
        units,
        recovered: Vec::new(),
        constructions,
        contraptions,
        battle_skills,
    })
}

fn player_from_side(
    side: &Side,
    player_id: &str,
    is_red: bool,
) -> Result<PlayerRoundState, String> {
    let economy = Economy::embedded()?;

    // Officers (including chain officers implied by blueprints).
    let mut active_officer_ids: Vec<String> =
        side.officers.iter().map(|id| id.to_string()).collect();
    for &bp_id in &side.blueprints {
        if let Some(officer_id) = mechcore_document::chain_officer(bp_id) {
            let officer_str = officer_id.to_string();
            if !active_officer_ids.contains(&officer_str) {
                active_officer_ids.push(officer_str);
            }
        }
    }
    let specialist_id = active_officer_ids.first().cloned();

    // Group unit technologies by their owning unit type ID.
    let mut techs_by_unit: BTreeMap<i32, Vec<String>> = BTreeMap::new();
    for &tech_id in &side.techs {
        if let Some(owner_unit_id) = economy.technology_owner(tech_id) {
            techs_by_unit
                .entry(owner_unit_id)
                .or_default()
                .push(tech_id.to_string());
        }
    }

    // Units.
    let mut units: Vec<BoardUnit> = Vec::with_capacity(side.units.len());
    for u in &side.units {
        let unit_id = CompiledCatalog::with_current(|c| c.unit_id_from_type(&u.type_name))
            .ok_or_else(|| format!("side {player_id}: unknown unit type {:?}", u.type_name))?;
        let level_i32 = u.level.unwrap_or(1);
        let level = u8::try_from(level_i32).map_err(|_| {
            format!(
                "side {player_id}: unit {:?} level {level_i32} out of u8 range",
                u.type_name
            )
        })?;
        let world_pos = local_to_world(u.position, is_red);
        let orientation = (u.rotated == Some(true)).then_some(90.0);
        let tech_ids = techs_by_unit.get(&unit_id).cloned().unwrap_or_default();
        let item_id = u.equipments.first().map(|id| id.to_string());
        let status = match u.source {
            UnitSource::Joined => UnitStatus::New,
            UnitSource::Legacy | UnitSource::Delivered => UnitStatus::Existing,
        };

        units.push(BoardUnit {
            item_ids: u.equipments.clone(),
            sell_supply: None,
            instance_id: u.index.to_string(),
            unit_id: unit_id.to_string(),
            level,
            x: world_pos.x,
            y: world_pos.y,
            orientation,
            position_known: true,
            tech_ids,
            item_id,
            status,
        });
    }

    // Tower upgrades: convert doc order [EnergyTower, ResearchCenter] back to native order.
    let mut tower_upgrades: Vec<ActionRef> = Vec::new();
    if side.tower_strengthen_levels.len() == TOWER_COUNT {
        let native_levels = if is_red {
            [
                side.tower_strengthen_levels[1],
                side.tower_strengthen_levels[0],
            ]
        } else {
            [
                side.tower_strengthen_levels[0],
                side.tower_strengthen_levels[1],
            ]
        };
        for (native_idx, &count) in native_levels.iter().enumerate() {
            for _ in 0..count.max(0) {
                tower_upgrades.push(ActionRef {
                    additional_positions: Vec::new(),
                    id: format!("strengthen:{native_idx}"),
                    name: format!("Strengthen tower {}", native_idx + 1),
                    is_unknown: false,
                    position: None,
                });
            }
        }
    }
    for &skill_id in &side.energy_tower_skills {
        tower_upgrades.push(ActionRef {
            additional_positions: Vec::new(),
            id: skill_id.to_string(),
            name: format!("energy_tower_skill:{skill_id}"),
            is_unknown: false,
            position: None,
        });
    }
    for &bp_id in &side.blueprints {
        tower_upgrades.push(ActionRef {
            additional_positions: Vec::new(),
            id: bp_id.to_string(),
            name: format!("blueprint:{bp_id}"),
            is_unknown: false,
            position: None,
        });
    }

    // Devices (contraptions and constructions).
    let mut devices: Vec<ActionRef> =
        Vec::with_capacity(side.contraptions.len() + side.constructions.len());
    let device_ref =
        |type_name: &str, id: Option<i32>, pos: LayoutPosition, is_red: bool| ActionRef {
            id: id.map_or_else(|| type_name.to_owned(), |id| id.to_string()),
            name: type_name.to_owned(),
            is_unknown: false,
            position: Some(local_to_world(pos, is_red)),
            additional_positions: Vec::new(),
        };
    for contraption in &side.contraptions {
        let id = CompiledCatalog::with_current(|catalog| {
            catalog
                .contraptions
                .get(&contraption.type_name)
                .map(|entry| entry.id)
        });
        devices.push(device_ref(
            &contraption.type_name,
            id,
            contraption.position,
            is_red,
        ));
    }
    for construction in &side.constructions {
        let id = CompiledCatalog::with_current(|catalog| {
            catalog
                .constructions
                .get(&construction.type_name)
                .map(|entry| entry.id)
        });
        devices.push(device_ref(
            &construction.type_name,
            id,
            construction.position,
            is_red,
        ));
    }

    // Battle skills -> active_spells. Standing terrain (retained oil areas and
    // shield airdrops) has no RoundSnapshot representation and is omitted here;
    // callers that have the original layout can restore it after conversion.
    let mut active_spells: Vec<ActionRef> = Vec::new();
    for entry in &side.battle_skills {
        let BattleSkillEntry::Release(release) = entry else {
            continue;
        };
        let skill_id = CompiledCatalog::with_current(|c| c.battle_skill_id(&release.type_name));
        let id = skill_id
            .map(|v| v.to_string())
            .unwrap_or_else(|| release.type_name.clone());
        let position = release
            .positions
            .first()
            .map(|&p| local_to_world(p, is_red));
        active_spells.push(ActionRef {
            additional_positions: release
                .positions
                .iter()
                .skip(1)
                .map(|&p| local_to_world(p, is_red))
                .collect(),
            id,
            name: release.type_name.clone(),
            is_unknown: skill_id.is_none(),
            position,
        });
    }

    Ok(PlayerRoundState {
        checkpoint: Default::default(),
        player_id: player_id.to_owned(),
        specialist_id,
        active_officer_ids,
        supply_spent: 0.0,
        checkpoint_supply: None,
        supply_available: None,
        estimated_army_value: 0.0,
        deployments_used: 0,
        reactor_hp: None,
        unlocked_units: Vec::new(),
        active_spells,
        tower_upgrades,
        devices,
        units,
        removed_units: Vec::new(),
        actions: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mechcore_document::{MOVEMENT_ENHANCEMENT_SKILL, RANGE_ENHANCEMENT_SKILL};

    fn empty_player(id: &str) -> PlayerRoundState {
        PlayerRoundState {
            checkpoint: Default::default(),
            player_id: id.to_owned(),
            specialist_id: None,
            active_officer_ids: Vec::new(),
            supply_spent: 0.0,
            checkpoint_supply: None,
            supply_available: None,
            estimated_army_value: 0.0,
            deployments_used: 0,
            reactor_hp: None,
            unlocked_units: Vec::new(),
            active_spells: Vec::new(),
            tower_upgrades: Vec::new(),
            devices: Vec::new(),
            units: Vec::new(),
            removed_units: Vec::new(),
            actions: Vec::new(),
        }
    }

    fn marksman_id() -> i32 {
        CompiledCatalog::with_current(|c| c.unit_id_from_type("marksman"))
            .expect("marksman must exist in pinned catalog")
    }

    #[test]
    fn tower_skill_ids_do_not_restore_replaced_blueprints() {
        let mut p = empty_player("red");
        p.active_officer_ids = vec!["20311".into(), "20300".into()];
        let upgrade = |id: &str, name: &str| ActionRef {
            id: id.into(),
            name: name.into(),
            is_unknown: false,
            position: None,
            additional_positions: vec![],
        };
        p.tower_upgrades = vec![
            upgrade("4", "Elite Recruitment"),
            upgrade("5", "Defense Enhancement"),
        ];
        let side = side_from_player(&p, true).unwrap();
        assert_eq!(side.blueprints, vec![5, 401]);
        assert!(side.energy_tower_skills.is_empty());
        p.tower_upgrades.push(upgrade("4", "Attack Enhancement"));
        assert_eq!(side_from_player(&p, true).unwrap().blueprints, vec![5, 401]);
    }

    /// `tb-domain` cannot depend on the engine, so its officer tables are copies.
    #[test]
    fn officer_tables_match_the_engine_economy() {
        use tb_domain::catalog::{RANDOM_EQUIPMENT_OFFICER, officer_equipment, recruit_level};
        let catalog = CompiledCatalog::embedded().unwrap();
        for id in 1..100_000 {
            let Some(officer) = catalog.economy.officer(id) else {
                continue;
            };
            let key = id.to_string();
            for unit in catalog.units.values().filter(|unit| unit.deployable) {
                let covered = officer.units.is_empty() || officer.units.contains(&unit.id);
                let level = if covered {
                    officer.shop_unit_level.max(1)
                } else {
                    1
                };
                assert_eq!(
                    i32::from(recruit_level(
                        std::slice::from_ref(&key),
                        &unit.id.to_string()
                    )),
                    level,
                    "officer {id}, unit {}",
                    unit.id
                );
            }
            assert_eq!(
                officer.random_equipment,
                key == RANDOM_EQUIPMENT_OFFICER,
                "officer {id}"
            );
            if !officer.random_equipment {
                let granted =
                    officer_equipment(&key).map_or_else(Vec::new, |(item, n)| vec![item; n]);
                assert_eq!(officer.equipment, granted, "officer {id}");
            }
        }
    }

    #[test]
    fn tower_levels_add_this_round_to_the_checkpoint() {
        let mut p = empty_player("red");
        // Native order on red is Research Center, then Energy Tower.
        p.checkpoint.tower_strengthen_levels = vec![1, 0];
        p.tower_upgrades.push(ActionRef {
            id: "strengthen:0".into(),
            name: "Strengthen tower 1".into(),
            is_unknown: false,
            position: None,
            additional_positions: vec![],
        });
        let levels =
            |p: &PlayerRoundState| side_from_player(p, true).unwrap().tower_strengthen_levels;
        assert_eq!(levels(&p), [0, 2]);
        p.tower_upgrades.clear();
        assert_eq!(levels(&p), [0, 1]);
    }

    #[test]
    fn field_recovery_removes_a_wall_from_the_fight() {
        let mut p = empty_player("red");
        p.checkpoint.constructions = vec![tb_domain::Construction {
            index: 3,
            id: 1,
            position: DomainPosition { x: -140.0, y: 55.0 },
            durability: vec![-1; 5],
        }];
        let walls = side_from_player(&p, true).unwrap().constructions;
        assert_eq!(walls.len(), 1);
        assert_eq!(walls[0].type_name, "defensive_wall");
        assert_eq!(walls[0].index, 3);
        assert_eq!(walls[0].position, LayoutPosition { x: 140, y: -55 });

        p.actions.push(tb_domain::RoundAction {
            kind: tb_domain::ActionKind::Sell,
            source_type: "PAD_ReleaseCommanderSkill".into(),
            instance_id: Some("construction:3".into()),
            unit_id: None,
            reference: None,
            position: None,
            cost: None,
            undone: false,
        });
        assert!(side_from_player(&p, true).unwrap().constructions.is_empty());
        p.actions[0].undone = true;
        assert_eq!(side_from_player(&p, true).unwrap().constructions.len(), 1);
    }

    #[test]
    fn intensive_training_is_resolved_before_combat() {
        let mut p = empty_player("blue");
        p.active_spells.push(ActionRef {
            additional_positions: Vec::new(),
            id: "1100001".into(),
            name: "Intensive Training".into(),
            is_unknown: false,
            position: None,
        });
        assert!(
            side_from_player(&p, false)
                .unwrap()
                .battle_skills
                .is_empty()
        );
        p.active_spells[0].id = "99999999".into();
        assert!(side_from_player(&p, false).is_err());
    }

    #[test]
    fn red_coordinates_are_negated_in_both_directions() {
        let unit_id = marksman_id();
        let mut blue = empty_player("p1");
        blue.units.push(BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: "0".to_owned(),
            unit_id: unit_id.to_string(),
            level: 1,
            x: -60.0,
            y: -120.0,
            orientation: None,
            position_known: true,
            tech_ids: Vec::new(),
            item_id: None,
            status: UnitStatus::Existing,
        });

        let mut red = empty_player("p2");
        red.units.push(BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: "0".to_owned(),
            unit_id: unit_id.to_string(),
            level: 2,
            x: 80.0,
            y: 150.0,
            orientation: Some(90.0),
            position_known: true,
            tech_ids: Vec::new(),
            item_id: None,
            status: UnitStatus::New,
        });

        let mut players = BTreeMap::new();
        players.insert("p1".to_owned(), blue);
        players.insert("p2".to_owned(), red);
        let round = RoundSnapshot {
            round_number: 3,
            players,
            outcome: None,
        };

        let layout = from_snapshot(&round, "p1", "p2", Some(1021)).expect("from_snapshot");
        assert_eq!(layout.kind, DocumentKind::Layout);
        assert_eq!(layout.round, 3);
        assert_eq!(layout.map_id, Some(1021));
        assert_eq!(
            layout.blue.units[0].position,
            LayoutPosition { x: -60, y: -120 }
        );
        assert_eq!(layout.blue.units[0].level, None);
        assert_eq!(layout.blue.units[0].rotated, None);
        assert_eq!(layout.blue.units[0].source, UnitSource::Legacy);

        assert_eq!(
            layout.red.units[0].position,
            LayoutPosition { x: -80, y: -150 }
        );
        assert_eq!(layout.red.units[0].level, Some(2));
        assert_eq!(layout.red.units[0].rotated, Some(true));
        assert_eq!(layout.red.units[0].source, UnitSource::Joined);

        let back = to_snapshot(&layout).expect("to_snapshot");
        assert_eq!(back.round_number, 3);
        let back_blue = &back.players["blue"].units[0];
        assert_eq!((back_blue.x, back_blue.y), (-60.0, -120.0));
        assert_eq!(back_blue.level, 1);
        assert_eq!(back_blue.orientation, None);
        assert_eq!(back_blue.status, UnitStatus::Existing);

        let back_red = &back.players["red"].units[0];
        assert_eq!((back_red.x, back_red.y), (80.0, 150.0));
        assert_eq!(back_red.level, 2);
        assert_eq!(back_red.orientation, Some(90.0));
        assert_eq!(back_red.status, UnitStatus::New);
    }

    #[test]
    fn tower_strengthen_swaps_for_red_and_round_trips() {
        let mut blue = empty_player("b");
        blue.tower_upgrades.push(ActionRef {
            additional_positions: Vec::new(),
            id: "strengthen:0".to_owned(),
            name: "Strengthen tower 1".to_owned(),
            is_unknown: false,
            position: None,
        });
        blue.tower_upgrades.push(ActionRef {
            additional_positions: Vec::new(),
            id: RANGE_ENHANCEMENT_SKILL.to_string(),
            name: "Range".to_owned(),
            is_unknown: false,
            position: None,
        });

        let mut red = empty_player("r");
        // Native index 0 on red is Research Center (doc index 1).
        red.tower_upgrades.push(ActionRef {
            additional_positions: Vec::new(),
            id: "strengthen:0".to_owned(),
            name: "Strengthen tower 1".to_owned(),
            is_unknown: false,
            position: None,
        });
        red.tower_upgrades.push(ActionRef {
            additional_positions: Vec::new(),
            id: "strengthen:0".to_owned(),
            name: "Strengthen tower 1".to_owned(),
            is_unknown: false,
            position: None,
        });
        red.tower_upgrades.push(ActionRef {
            additional_positions: Vec::new(),
            id: MOVEMENT_ENHANCEMENT_SKILL.to_string(),
            name: "Movement".to_owned(),
            is_unknown: false,
            position: None,
        });

        let mut players = BTreeMap::new();
        players.insert("b".to_owned(), blue);
        players.insert("r".to_owned(), red);
        let round = RoundSnapshot {
            round_number: 2,
            players,
            outcome: None,
        };

        let layout = from_snapshot(&round, "b", "r", None).expect("from_snapshot");
        assert_eq!(layout.blue.tower_strengthen_levels, vec![1, 0]);
        assert_eq!(
            layout.blue.energy_tower_skills,
            vec![RANGE_ENHANCEMENT_SKILL]
        );
        assert_eq!(layout.red.tower_strengthen_levels, vec![0, 2]);
        assert_eq!(
            layout.red.energy_tower_skills,
            vec![MOVEMENT_ENHANCEMENT_SKILL]
        );

        let back = to_snapshot(&layout).expect("to_snapshot");
        let red_strengthens: Vec<&str> = back.players["red"]
            .tower_upgrades
            .iter()
            .filter(|a| a.id.starts_with("strengthen:"))
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(red_strengthens, vec!["strengthen:0", "strengthen:0"]);
    }

    #[test]
    fn rejects_unknown_position_and_missing_player() {
        let unit_id = marksman_id();
        let mut blue = empty_player("b");
        blue.units.push(BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: "0".to_owned(),
            unit_id: unit_id.to_string(),
            level: 1,
            x: 0.0,
            y: -50.0,
            orientation: None,
            position_known: false,
            tech_ids: Vec::new(),
            item_id: None,
            status: UnitStatus::Existing,
        });
        let mut players = BTreeMap::new();
        players.insert("b".to_owned(), blue);
        players.insert("r".to_owned(), empty_player("r"));
        let round = RoundSnapshot {
            round_number: 1,
            players,
            outcome: None,
        };

        assert!(from_snapshot(&round, "b", "r", None).is_err());
        assert!(from_snapshot(&round, "missing", "r", None).is_err());
    }
}
