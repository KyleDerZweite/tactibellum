//! Atomic deployments and the compatibility play generator.
//!
//! Produces a deterministic, bounded list of legal deployment plays from a
//! [`Decision`] snapshot for the current build rules:
//! - Play 0 is always `"Save"` (unchanged board, cost 0).
//! - Single unit buys across varied legal placements (front/mid/back and flanks
//!   from round 2 onward), enforcing supply, unlock cost, titan round gate,
//!   deployment slots, zone bounds, and footprint collisions against existing
//!   squads and towers.
//! - Single squad upgrades (round 2+, level < 9, half base unit cost).
//! - Single unit techs (deployed unit types, known catalog tech cost plus
//!   200 supply per already-researched tech on that unit, up to 4 techs).
//! - Bounded two-action combinations (double buy, buy + tech, buy + upgrade,
//!   upgrade + tech) when budget and slots allow.
//!
//! Every returned [`Play`] has `round.outcome == None`.

mod abilities;
pub mod atomic;

/// Resolve the active economy separately for each seat before generating plays.
pub trait Shop {
    fn price(&self, decision: &mut Decision, patch: &PatchData) -> Result<(), String>;
}
pub use abilities::{AREA_SKILLS, Availability, ShopPrice};

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use tb_board::{
    FLANK_OPENS_IN_ROUND, Rect, STANDARD_MAP_IDS, Side, TOWER_FOOTPRINT, TOWERS, board_side,
    flank_zones, main_zone,
};
use tb_domain::catalog::MAX_UNIT_LEVEL;
use tb_domain::{
    ActionRef, BoardUnit, MatchMode, MatchSnapshot, PatchData, PatchUnit, PlayerRoundState,
    Position, RoundSnapshot, UnitStatus,
};

use tb_analysis::armory::id_order;
use tb_analysis::live_calc::LiveSide;
use tb_analysis::metrics::{ESTIMATED_DEPLOYMENT_SLOTS, unit_value};

/// Earliest round in which titan-role units may be unlocked/bought.
pub const TITAN_ROUND: u32 = 4;
/// Maximum number of techs a single unit type can hold.
pub const MAX_TECHS_PER_UNIT: usize = 4;
/// Additional supply cost per tech already researched on the same unit type.
pub const TECH_STEP_COST: u32 = 200;

const MAX_BUY_UNITS: usize = 8;
const MAX_UPGRADES: usize = 8;
const MAX_TECHS: usize = 10;
const MAX_COMBOS: usize = 12;

/// Canonical 1v1 decision state shared between live, replay and search callers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub round: RoundSnapshot,
    pub blue: String,
    pub red: String,
    pub map_id: Option<i32>,
    pub own_blue: bool,
    pub supply: u32,
    pub slots: u8,
    #[serde(default)]
    pub availability: Availability,
    pub inferred: bool,
    /// Live loadouts, blue then red. Missing replay loadouts allow hypothetical techs.
    #[serde(default)]
    pub loadouts: Option<[tb_analysis::live_calc::LiveLoadout; 2]>,
}

/// One candidate play from a [`Decision`].
#[derive(Debug, Clone, PartialEq)]
pub struct Play {
    pub label: String,
    pub cost: u32,
    pub round: RoundSnapshot,
}

impl Decision {
    /// Player ID of the acting side.
    pub fn own_id(&self) -> &str {
        if self.own_blue { &self.blue } else { &self.red }
    }

    /// Player ID of the opposing side.
    pub fn enemy_id(&self) -> &str {
        if self.own_blue { &self.red } else { &self.blue }
    }

    /// Build a [`Decision`] from a 1v1 replay [`MatchSnapshot`] at `round_number`.
    ///
    /// Strips any recorded fight outcome. When `supply` or `slots` is omitted,
    /// values are inferred from the snapshot (or default deployment slots) and
    /// `inferred` is set to `true`.
    pub fn from_replay_round(
        snapshot: &MatchSnapshot,
        round_number: u32,
        own_player_id: &str,
        supply: Option<u32>,
        slots: Option<u8>,
    ) -> Result<Self, String> {
        if snapshot.meta.mode != MatchMode::OneVsOne || snapshot.meta.players.len() != 2 {
            return Err("replay decision requires a 1v1 match with two players".to_owned());
        }
        if round_number == 0 {
            return Err("round_number must be >= 1".to_owned());
        }
        let round_ref = snapshot
            .round(round_number)
            .ok_or_else(|| format!("round {round_number} not found in snapshot"))?;

        let map_id = match snapshot.meta.map_id.as_deref() {
            Some(raw) => Some(
                raw.parse::<i32>()
                    .map_err(|_| format!("invalid map_id '{raw}' in replay snapshot"))?,
            ),
            None => None,
        };

        let p0 = &snapshot.meta.players[0].id;
        let p1 = &snapshot.meta.players[1].id;
        let (blue, red) = if board_side(snapshot, p0) == Side::South {
            (p0.clone(), p1.clone())
        } else {
            (p1.clone(), p0.clone())
        };

        let own_blue = if own_player_id == blue {
            true
        } else if own_player_id == red {
            false
        } else {
            return Err(format!(
                "own_player_id '{own_player_id}' is not a player in this match"
            ));
        };

        let own_state = round_ref
            .players
            .get(own_player_id)
            .ok_or_else(|| format!("player '{own_player_id}' missing in round {round_number}"))?;

        let mut inferred = false;
        let resolved_supply = match supply {
            Some(s) => s,
            None => {
                inferred = true;
                own_state
                    .supply_available
                    .or(own_state.checkpoint_supply)
                    .filter(|v| v.is_finite() && *v >= 0.0)
                    .map_or(0, |v| v.round() as u32)
            }
        };
        let resolved_slots = match slots {
            Some(s) => s,
            None => {
                inferred = true;
                ESTIMATED_DEPLOYMENT_SLOTS as u8
            }
        };

        let mut round = round_ref.clone();
        round.outcome = None;

        let decision = Self {
            round,
            blue,
            red,
            map_id,
            own_blue,
            availability: Default::default(),
            loadouts: None,
            supply: resolved_supply,
            slots: resolved_slots,
            inferred,
        };
        validate_decision(&decision)?;
        Ok(decision)
    }

    /// Build a [`Decision`] from live calculator inputs ([`LiveSide`]).
    ///
    /// Places `own_side` as `"blue"` (South) and `enemy_side` as `"red"` (North).
    /// When `own_side.remaining_supply` or `slots` is missing, falls back to
    /// conservative defaults and sets `inferred = true`.
    pub fn from_live(
        own_side: &LiveSide,
        enemy_side: &LiveSide,
        round_number: u32,
        map_id: Option<i32>,
        slots: Option<u8>,
        patch: &PatchData,
    ) -> Result<Self, String> {
        if round_number == 0 {
            return Err("round_number must be >= 1".to_owned());
        }
        let mut inferred = false;
        let supply = match own_side.remaining_supply {
            Some(v) if v < 0 => {
                return Err(format!("negative remaining_supply ({v}) is invalid"));
            }
            Some(v) => v as u32,
            None => {
                inferred = true;
                0
            }
        };
        let resolved_slots = match slots {
            Some(s) => s,
            None => {
                inferred = true;
                ESTIMATED_DEPLOYMENT_SLOTS as u8
            }
        };

        let blue_id = "blue".to_owned();
        let red_id = "red".to_owned();
        let mut players = BTreeMap::new();
        players.insert(
            blue_id.clone(),
            live_side_to_player_state(&blue_id, own_side, patch)?,
        );
        players.insert(
            red_id.clone(),
            live_side_to_player_state(&red_id, enemy_side, patch)?,
        );

        let decision = Self {
            round: RoundSnapshot {
                round_number,
                players,
                outcome: None,
            },
            blue: blue_id,
            red: red_id,
            map_id,
            availability: Default::default(),
            loadouts: Some([
                own_side.loadout.clone().unwrap_or_default(),
                enemy_side.loadout.clone().unwrap_or_default(),
            ]),
            own_blue: true,
            supply,
            slots: resolved_slots,
            inferred,
        };
        validate_decision(&decision)?;
        Ok(decision)
    }
}

fn live_side_to_player_state(
    player_id: &str,
    side: &LiveSide,
    patch: &PatchData,
) -> Result<PlayerRoundState, String> {
    let mut units = Vec::with_capacity(side.squads.len());
    let mut estimated_army_value = 0.0;

    for (idx, squad) in side.squads.iter().enumerate() {
        if squad.level == 0 || squad.level > MAX_UNIT_LEVEL {
            return Err(format!(
                "invalid squad level {} for unit {}",
                squad.level, squad.unit_id
            ));
        }
        let (x, y, position_known) = match squad.position {
            Some((px, py)) => {
                if !px.is_finite() || !py.is_finite() {
                    return Err(format!(
                        "non-finite position ({px}, {py}) for unit {}",
                        squad.unit_id
                    ));
                }
                // Live edits use free pointer coordinates. Project off-grid
                // centers on the simulation copy, keeping the editor untouched.
                let (w, h) = footprint_of(&squad.unit_id.to_string(), patch);
                let point = Position { x: px, y: py };
                (px, py, !squad.estimated && grid(point, w, h) == point)
            }
            None => (0.0, 0.0, false),
        };
        let tech_ids = side
            .bought_techs
            .get(&squad.unit_id)
            .map(|ids| ids.iter().map(u32::to_string).collect())
            .unwrap_or_default();

        let unit = BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: format!("{player_id}-live-{idx}"),
            unit_id: squad.unit_id.to_string(),
            level: squad.level,
            x,
            y,
            orientation: None,
            position_known,
            tech_ids,
            item_id: squad.item_id.map(|id| id.to_string()),
            status: UnitStatus::Existing,
        };
        estimated_army_value += unit_value(&unit, patch);
        units.push(unit);
    }

    let devices = side
        .devices
        .iter()
        .map(|d| {
            let id = d.id.to_string();
            let name = patch.devices.get(&id).map_or_else(
                || format!("Unknown Device #{id}"),
                |entry| entry.name.clone(),
            );
            ActionRef {
                additional_positions: Vec::new(),
                id,
                name,
                is_unknown: !patch.devices.contains_key(&d.id.to_string()),
                position: Some(Position {
                    x: d.position.0,
                    y: d.position.1,
                }),
            }
        })
        .collect();

    Ok(PlayerRoundState {
        checkpoint: Default::default(),
        player_id: player_id.to_owned(),
        specialist_id: None,
        active_officer_ids: Vec::new(),
        supply_spent: 0.0,
        checkpoint_supply: None,
        supply_available: side.remaining_supply.map(f64::from),
        estimated_army_value,
        deployments_used: 0,
        reactor_hp: side.reactor_hp,
        unlocked_units: side.unlocked_units.iter().map(u32::to_string).collect(),
        active_spells: Vec::new(),
        tower_upgrades: Vec::new(),
        devices,
        units,
        removed_units: Vec::new(),
        actions: Vec::new(),
    })
}

/// Generate a bounded, deterministic list of candidate plays for `d`.
///
/// The first returned play is always `"Save"` with `cost == 0` and the board
/// unchanged (with `outcome` stripped). Rejects invalid inputs with `Err`.
pub fn generate(d: &Decision, patch: &PatchData) -> Result<Vec<Play>, String> {
    validate_decision(d)?;

    let mut base_round = d.round.clone();
    base_round.outcome = None;

    let mut plays = Vec::new();
    plays.push(Play {
        label: "Save".to_owned(),
        cost: 0,
        round: base_round.clone(),
    });

    let own_id = d.own_id();
    let own_side = infer_own_side(d);
    let own_state = base_round
        .players
        .get(own_id)
        .ok_or_else(|| format!("own player '{own_id}' missing from round"))?;

    abilities::special(d, patch, &mut plays);
    let move_limit = plays.len() + 4;
    let mut movable = own_state.units.iter().enumerate().collect::<Vec<_>>();
    movable.sort_by_key(|(index, _)| d.availability.redeploy != Some(*index));
    for (index, squad) in movable {
        if plays.len() >= move_limit {
            break;
        }
        let free = squad.status == UnitStatus::New
            || squad.item_id.as_deref() == Some("13040001")
            || squad
                .tech_ids
                .iter()
                .any(|id| matches!(id.as_str(), "1606" | "1611" | "1616"));
        if (!free && d.availability.redeploy != Some(index)) || !squad.position_known {
            continue;
        }
        let Some(unit) = patch.unit(&squad.unit_id) else {
            continue;
        };
        let mut vacant = base_round.clone();
        vacant
            .players
            .get_mut(own_id)
            .expect("validated seat")
            .units
            .remove(index);
        for (zone, pos) in find_varied_placements(
            &vacant,
            own_side,
            d.round.round_number,
            footprint_of(&squad.unit_id, patch),
            is_rotated_orientation(squad.orientation),
            5,
            patch,
        )
        .into_iter()
        .filter(|(_, p)| (p.x, p.y) != (squad.x, squad.y))
        .take(2)
        {
            let mut round = base_round.clone();
            let moved = &mut round.players.get_mut(own_id).expect("validated seat").units[index];
            moved.x = pos.x;
            moved.y = pos.y;
            plays.push(Play {
                label: format!(
                    "{} {} ({}, {}) to {zone} ({}, {})",
                    if free { "Move" } else { "Redeploy" },
                    unit.name,
                    squad.x,
                    squad.y,
                    pos.x,
                    pos.y
                ),
                cost: 0,
                round,
            });
        }
    }

    let mut single_buys: Vec<SingleBuy> = Vec::new();
    let mut placement_variants = Vec::new();
    if d.slots > 0 {
        let candidates = select_buy_candidates(d, own_state, patch);
        for (unit, cost) in candidates {
            if !can_unlock(d, own_state, unit, 0) {
                continue;
            }
            let placements = [false, true].into_iter().flat_map(|rotated| {
                let raw = footprint_of(&unit.id, patch);
                let mut options = find_varied_placements(
                    &base_round,
                    own_side,
                    d.round.round_number,
                    raw,
                    rotated,
                    5,
                    patch,
                );
                let sign = if own_side == Side::South { -1. } else { 1. };
                let (w, h) = effective_dimensions(raw, rotated, false);
                for (name, y) in [
                    ("Front edge", 10. + h / 2.),
                    ("Behind tower", 180. + h / 2.),
                ] {
                    if let Some(pos) = [-140., 140.]
                        .into_iter()
                        .map(|x| grid(Position { x, y: sign * y }, w, h))
                        .find(|&p| fits(&base_round, main_zone(own_side), p, (w, h), patch))
                    {
                        options.push((name, pos));
                    }
                }
                options
                    .into_iter()
                    .map(move |(zone, pos)| (zone, pos, rotated))
            });
            for (variant, (zone_label, pos, rotated)) in placements.enumerate() {
                let Some(mut next_round) =
                    apply_buy(&base_round, d, unit, pos, cost, patch, "buy-1")
                else {
                    continue;
                };
                if rotated {
                    next_round
                        .players
                        .get_mut(own_id)
                        .expect("validated decision contains the acting seat")
                        .units
                        .last_mut()
                        .expect("buy appended the new squad")
                        .orientation = Some(90.);
                }
                let suffix = if rotated { " rotated" } else { "" };
                let label = format!(
                    "Buy {} @ {zone_label} ({}, {}){suffix}",
                    unit.name, pos.x, pos.y
                );
                single_buys.push(SingleBuy {
                    unit_id: unit.id.clone(),
                    unit_name: unit.name.clone(),
                    zone_label: format!("{zone_label} ({}, {}){suffix}", pos.x, pos.y),
                    cost,
                    round: next_round.clone(),
                });
                placement_variants.push((
                    variant,
                    Play {
                        label,
                        cost,
                        round: next_round,
                    },
                ));
            }
        }
        // Give every unit a first placement before later variants.
        placement_variants.sort_by_key(|(variant, _)| *variant);
        plays.extend(placement_variants.into_iter().map(|(_, p)| p));
    }

    let loadout = d
        .loadouts
        .as_ref()
        .map(|maps| &maps[usize::from(!d.own_blue)]);
    let upgrades = generate_upgrades(&base_round, d, d.supply, patch);
    for up in upgrades.iter().take(MAX_UPGRADES) {
        plays.push(Play {
            label: up.label.clone(),
            cost: up.cost,
            round: up.round.clone(),
        });
    }

    let techs = generate_techs(&base_round, d, d.supply, patch, loadout);
    for tech in techs.iter().take(MAX_TECHS) {
        plays.push(Play {
            label: tech.label.clone(),
            cost: tech.cost,
            round: tech.round.clone(),
        });
    }

    let mut combos_added = 0usize;

    // Combo 1: Two buys (requires slots >= 2).
    if d.slots >= 2 && combos_added < MAX_COMBOS {
        let mut seen_pairs: BTreeSet<(String, String)> = BTreeSet::new();
        for first in single_buys.iter().take(6) {
            if combos_added >= MAX_COMBOS {
                break;
            }
            let remaining = d.supply.saturating_sub(first.cost);
            if remaining == 0 {
                continue;
            }
            let Some(after_first_own) = first.round.players.get(own_id) else {
                continue;
            };
            let second_candidates =
                select_buy_candidates_with_budget(d, after_first_own, remaining, patch);
            for (unit2, cost2) in second_candidates.into_iter().take(3) {
                if combos_added >= MAX_COMBOS {
                    break;
                }
                let used = u8::from(
                    after_first_own.unlocked_units.len() > own_state.unlocked_units.len()
                        && !own_state.units.iter().any(|u| u.unit_id == first.unit_id),
                );
                if !can_unlock(d, after_first_own, unit2, used) {
                    continue;
                }
                let pair_key = if first.unit_id <= unit2.id {
                    (first.unit_id.clone(), unit2.id.clone())
                } else {
                    (unit2.id.clone(), first.unit_id.clone())
                };
                if !seen_pairs.insert(pair_key) {
                    continue;
                }
                let placements2 = find_varied_placements(
                    &first.round,
                    own_side,
                    d.round.round_number,
                    footprint_of(&unit2.id, patch),
                    false,
                    1,
                    patch,
                );
                if let Some((zone2, pos2)) = placements2.into_iter().next()
                    && let Some(combo_round) =
                        apply_buy(&first.round, d, unit2, pos2, cost2, patch, "buy-2")
                {
                    let total_cost = first.cost + cost2;
                    plays.push(Play {
                        label: format!(
                            "Buy {} @ {} + Buy {} @ {zone2} ({}, {})",
                            first.unit_name, first.zone_label, unit2.name, pos2.x, pos2.y
                        ),
                        cost: total_cost,
                        round: combo_round,
                    });
                    combos_added += 1;
                }
            }
        }
    }

    // Combo 2: Buy + Tech.
    if combos_added < MAX_COMBOS {
        for buy in single_buys.iter().take(4) {
            if combos_added >= MAX_COMBOS {
                break;
            }
            let remaining = d.supply.saturating_sub(buy.cost);
            if remaining == 0 {
                continue;
            }
            let follow_techs = generate_techs(&buy.round, d, remaining, patch, loadout);
            if let Some(tech) = follow_techs.into_iter().next() {
                plays.push(Play {
                    label: format!(
                        "Buy {} @ {} + {}",
                        buy.unit_name, buy.zone_label, tech.label
                    ),
                    cost: buy.cost + tech.cost,
                    round: tech.round,
                });
                combos_added += 1;
            }
        }
    }

    // Combo 3: Buy + Upgrade.
    if combos_added < MAX_COMBOS && d.round.round_number >= 2 {
        for buy in single_buys.iter().take(4) {
            if combos_added >= MAX_COMBOS {
                break;
            }
            let remaining = d.supply.saturating_sub(buy.cost);
            if remaining == 0 {
                continue;
            }
            let follow_ups = generate_upgrades(&buy.round, d, remaining, patch);
            if let Some(up) = follow_ups.into_iter().next() {
                plays.push(Play {
                    label: format!("Buy {} @ {} + {}", buy.unit_name, buy.zone_label, up.label),
                    cost: buy.cost + up.cost,
                    round: up.round,
                });
                combos_added += 1;
            }
        }
    }

    // Combo 4: Upgrade + Tech.
    if combos_added < MAX_COMBOS && d.round.round_number >= 2 {
        for up in upgrades.iter().take(3) {
            if combos_added >= MAX_COMBOS {
                break;
            }
            let remaining = d.supply.saturating_sub(up.cost);
            if remaining == 0 {
                continue;
            }
            let follow_techs = generate_techs(&up.round, d, remaining, patch, loadout);
            if let Some(tech) = follow_techs.into_iter().next() {
                plays.push(Play {
                    label: format!("{} + {}", up.label, tech.label),
                    cost: up.cost + tech.cost,
                    round: tech.round,
                });
                combos_added += 1;
            }
        }
    }

    Ok(plays)
}

fn validate_decision(d: &Decision) -> Result<(), String> {
    if d.round.round_number == 0 {
        return Err("round_number must be >= 1".to_owned());
    }
    if d.blue.is_empty() || d.red.is_empty() {
        return Err("blue and red player IDs must be non-empty".to_owned());
    }
    if d.blue == d.red {
        return Err("blue and red player IDs must be distinct".to_owned());
    }
    if d.round.players.len() != 2
        || !d.round.players.contains_key(&d.blue)
        || !d.round.players.contains_key(&d.red)
    {
        return Err("round must contain exactly the blue and red players".to_owned());
    }
    if let Some(id) = d.map_id {
        let id_str = id.to_string();
        if !STANDARD_MAP_IDS.contains(&id_str.as_str()) {
            return Err(format!(
                "unsupported non-standard map_id {id}; standard 1v1 map required"
            ));
        }
    }
    for (player_id, state) in &d.round.players {
        for unit in &state.units {
            if !unit.x.is_finite() || !unit.y.is_finite() {
                return Err(format!(
                    "unit '{}' for player '{player_id}' has non-finite coordinates",
                    unit.instance_id
                ));
            }
            if unit.level == 0 || unit.level > MAX_UNIT_LEVEL {
                return Err(format!(
                    "unit '{}' for player '{player_id}' has invalid level {}",
                    unit.instance_id, unit.level
                ));
            }
        }
    }
    Ok(())
}

fn infer_own_side(d: &Decision) -> Side {
    let default_side = if d.own_blue { Side::South } else { Side::North };
    let Some(own) = d.round.players.get(d.own_id()) else {
        return default_side;
    };
    let vote: f64 = own
        .units
        .iter()
        .filter(|u| u.position_known && u.x.abs() <= 300.0 && u.y.abs() >= 10.0)
        .map(|u| u.y.signum())
        .sum();
    if vote > 0.0 {
        Side::North
    } else if vote < 0.0 {
        Side::South
    } else {
        default_side
    }
}

struct SingleBuy {
    unit_id: String,
    unit_name: String,
    zone_label: String,
    cost: u32,
    round: RoundSnapshot,
}

struct SimplePlay {
    label: String,
    cost: u32,
    round: RoundSnapshot,
}

fn unit_buy_cost(unit: &PatchUnit, own: &PlayerRoundState) -> Option<u32> {
    if !unit.cost.is_finite() || unit.cost < 0.0 {
        return None;
    }
    let base = unit.cost.round() as u32;
    let already_unlocked = own.unlocked_units.iter().any(|id| id == &unit.id)
        || own.units.iter().any(|u| u.unit_id == unit.id);
    let unlock = if already_unlocked {
        0
    } else {
        match unit.unlock_cost {
            Some(c) if c.is_finite() && c >= 0.0 => c.round() as u32,
            Some(_) => return None,
            None => return None,
        }
    };
    base.checked_add(unlock)
}

fn select_buy_candidates<'a>(
    d: &Decision,
    own: &PlayerRoundState,
    patch: &'a PatchData,
) -> Vec<(&'a PatchUnit, u32)> {
    select_buy_candidates_with_budget(d, own, d.supply, patch)
}

fn select_buy_candidates_with_budget<'a>(
    d: &Decision,
    own: &PlayerRoundState,
    budget: u32,
    patch: &'a PatchData,
) -> Vec<(&'a PatchUnit, u32)> {
    let mut all: Vec<(&PatchUnit, u32, bool)> = patch
        .units
        .values()
        .filter_map(|unit| {
            if unit.has_role("titan") && d.round.round_number < TITAN_ROUND {
                return None;
            }
            let cost = if let Some(price) = d.availability.shop.get(&unit.id) {
                let unlocked = own.unlocked_units.contains(&unit.id)
                    || own.units.iter().any(|u| u.unit_id == unit.id);
                price
                    .buy
                    .checked_add(if unlocked { 0 } else { price.unlock })?
            } else {
                unit_buy_cost(unit, own)?
            };
            if cost > budget {
                return None;
            }
            let already_unlocked = own.unlocked_units.iter().any(|id| id == &unit.id)
                || own.units.iter().any(|u| u.unit_id == unit.id);
            Some((unit, cost, already_unlocked))
        })
        .collect();

    // Deterministic varied ordering: prioritize already-unlocked units, then higher cost
    // (within budget) to surface impactful options alongside cheaper ones, breaking ties by ID.
    all.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| id_order(&a.0.id).cmp(&id_order(&b.0.id)))
    });

    // Pick a varied subset across tiers/costs so we don't only pick one tier.
    let mut selected = Vec::with_capacity(MAX_BUY_UNITS);
    let mut seen_tiers: BTreeSet<u16> = BTreeSet::new();
    for &(unit, cost, _) in &all {
        if selected.len() >= MAX_BUY_UNITS {
            break;
        }
        if seen_tiers.insert(unit.tier) {
            selected.push((unit, cost));
        }
    }
    for &(unit, cost, _) in &all {
        if selected.len() >= MAX_BUY_UNITS {
            break;
        }
        if !selected.iter().any(|(u, _)| u.id == unit.id) {
            selected.push((unit, cost));
        }
    }
    selected
}

fn footprint_of(unit_id: &str, patch: &PatchData) -> (f64, f64) {
    patch
        .unit(unit_id)
        .filter(|u| {
            u.footprint.width.is_finite()
                && u.footprint.width > 0.0
                && u.footprint.height.is_finite()
                && u.footprint.height > 0.0
        })
        .map_or((20.0, 20.0), |u| (u.footprint.width, u.footprint.height))
}

fn rect_contains_footprint(zone: Rect, pos: Position, width: f64, height: f64) -> bool {
    let hw = width * 0.5;
    let hh = height * 0.5;
    pos.x - hw >= zone.x
        && pos.x + hw <= zone.x + zone.width
        && pos.y - hh >= zone.y
        && pos.y + hh <= zone.y + zone.height
}

fn aabb_overlaps(a_pos: Position, a_w: f64, a_h: f64, b_pos: Position, b_w: f64, b_h: f64) -> bool {
    let dx = (a_pos.x - b_pos.x).abs();
    let dy = (a_pos.y - b_pos.y).abs();
    dx < (a_w + b_w) * 0.5 - 1e-6 && dy < (a_h + b_h) * 0.5 - 1e-6
}

fn can_unlock(d: &Decision, own: &PlayerRoundState, unit: &PatchUnit, used: u8) -> bool {
    d.availability.unlocks.unwrap_or(1) > used
        || own.unlocked_units.contains(&unit.id)
        || own.units.iter().any(|u| u.unit_id == unit.id)
}

fn is_rotated_orientation(orientation: Option<f64>) -> bool {
    orientation.is_some_and(|a| a.rem_euclid(180.) == 90.)
}

/// Whether a world position lies in either side's flank lanes.
fn is_flank_position(pos: Position) -> bool {
    flank_zones(Side::South)
        .into_iter()
        .chain(flank_zones(Side::North))
        .any(|zone| zone.contains(pos))
}

/// Occupied footprint on the 10 m grid: a unit is turned quarter a turn when
/// explicitly rotated, and once more in a flank.
fn effective_dimensions((w, h): (f64, f64), rotated: bool, in_flank: bool) -> (f64, f64) {
    if rotated ^ in_flank { (h, w) } else { (w, h) }
}

fn dimensions(u: &BoardUnit, patch: &PatchData) -> (f64, f64) {
    let raw = footprint_of(&u.unit_id, patch);
    let in_flank = is_flank_position(Position { x: u.x, y: u.y });
    effective_dimensions(raw, is_rotated_orientation(u.orientation), in_flank)
}

// Build 2386 construction and interceptor dimensions in metres. Shields
// and missiles have a radius but do not reserve deployment cells.
fn obstacle(id: &str) -> Option<(f64, f64)> {
    match id {
        "1" => Some((60., 10.)),
        "2" | "3" => Some((20., 20.)),
        "30001" => Some((30., 30.)),
        _ => None,
    }
}

fn fits(
    round: &RoundSnapshot,
    zone: Rect,
    pos: Position,
    (w, h): (f64, f64),
    patch: &PatchData,
) -> bool {
    if !rect_contains_footprint(zone, pos, w, h) {
        return false;
    }
    for tower in TOWERS {
        if aabb_overlaps(pos, w, h, tower.at, TOWER_FOOTPRINT, TOWER_FOOTPRINT) {
            return false;
        }
    }
    for state in round.players.values() {
        let blocked = |id: &str, at: Position| {
            obstacle(id).is_some_and(|(dw, dh)| aabb_overlaps(pos, w, h, at, dw, dh))
        };
        if state
            .devices
            .iter()
            .any(|d| d.position.is_some_and(|at| blocked(&d.id, at)))
            || state.checkpoint.constructions.iter().any(|c| {
                !state.actions.iter().any(|a| {
                    !a.undone
                        && a.kind == tb_domain::ActionKind::Sell
                        && a.instance_id.as_deref() == Some(&format!("construction:{}", c.index))
                }) && blocked(&c.id.to_string(), c.position)
            })
        {
            return false;
        }
        for existing in &state.units {
            if !existing.position_known {
                continue;
            }
            let (ew, eh) = dimensions(existing, patch);
            if aabb_overlaps(
                pos,
                w,
                h,
                Position {
                    x: existing.x,
                    y: existing.y,
                },
                ew,
                eh,
            ) {
                return false;
            }
        }
    }
    true
}

// Footprint edges must lie on tile boundaries, even for odd-width squads.
fn grid(p: Position, w: f64, h: f64) -> Position {
    let snap = |v: f64, size: f64| ((v - size / 2.) / 10.).round() * 10. + size / 2.;
    Position {
        x: snap(p.x, w),
        y: snap(p.y, h),
    }
}

/// Materialize missing positions only on a projected copy. Preserve the
/// uncertainty flag and avoid occupied cells before handing off to combat.
pub fn project_positions(d: &mut Decision, patch: &PatchData) -> Result<(), String> {
    for (id, side) in [(&d.blue, Side::South), (&d.red, Side::North)] {
        let Some(player) = d.round.players.get(id) else {
            return Err("Missing seat".into());
        };
        for i in 0..player.units.len() {
            let u = &d.round.players[id].units[i];
            if u.position_known {
                continue;
            }
            patch.unit(&u.unit_id).ok_or("Unknown unit footprint")?;
            let flank = flank_zones(side).into_iter().find(|zone| {
                d.round.round_number >= FLANK_OPENS_IN_ROUND
                    && zone.contains(Position { x: u.x, y: u.y })
            });
            let in_flank = flank.is_some();
            let zone = flank.unwrap_or_else(|| main_zone(side));
            let near = Position {
                x: u.x,
                y: if u.y == 0. { zone.y + 150. } else { u.y },
            };
            let (w, h) = effective_dimensions(
                footprint_of(&u.unit_id, patch),
                is_rotated_orientation(u.orientation),
                in_flank,
            );
            let pos = (0..(zone.width / 10.) as i32)
                .flat_map(|x| {
                    (0..(zone.height / 10.) as i32).map(move |y| Position {
                        x: zone.x + f64::from(x) * 10. + w / 2.,
                        y: zone.y + f64::from(y) * 10. + h / 2.,
                    })
                })
                .filter(|&p| fits(&d.round, zone, p, (w, h), patch))
                .min_by_key(|p| ((near.x - p.x).powi(2) + (near.y - p.y).powi(2)) as u64)
                .ok_or("No room to project this board")?;
            let target = &mut d
                .round
                .players
                .get_mut(id)
                .expect("validated decision contains the reprojected seat")
                .units[i];
            target.x = pos.x;
            target.y = pos.y;
            target.position_known = true;
            d.inferred = true;
        }
    }
    Ok(())
}

/// Stable world-grid ID. Both rotations have separate IDs, even for square squads.
pub fn anchor_id(pos: Position, rotated: bool) -> i32 {
    let x = ((pos.x + 360.) / 5.).round() as i32;
    let y = ((pos.y + 310.) / 5.).round() as i32;
    (y * 145 + x) * 2 + i32::from(rotated)
}

/// Nearest footprint-aligned cell. Grid rows include the front edge and both
/// rows touching a tower. Keep the requested rotation whenever distances tie.
pub fn nearest_anchor(
    round: &RoundSnapshot,
    red: bool,
    unit: &BoardUnit,
    legacy: bool,
    patch: &PatchData,
) -> Option<(Position, bool)> {
    let side = if red { Side::North } else { Side::South };
    let dims = footprint_of(&unit.unit_id, patch);
    let distance = |p: Position| (unit.x - p.x).hypot(unit.y - p.y);
    if legacy {
        return find_varied_placements(round, side, round.round_number, dims, false, 5, patch)
            .into_iter()
            .map(|(_, p)| (p, false))
            .min_by(|(a, _), (b, _)| distance(*a).total_cmp(&distance(*b)));
    }
    let rotated = is_rotated_orientation(unit.orientation);
    let mut best = None;
    let mut min = f64::INFINITY;
    for turn in [rotated, !rotated] {
        for (i, zone) in std::iter::once(main_zone(side))
            .chain(flank_zones(side))
            .enumerate()
        {
            if i > 0 && round.round_number < FLANK_OPENS_IN_ROUND {
                break;
            }
            let (w, h) = effective_dimensions(dims, turn, i > 0);
            let near = grid(
                Position {
                    x: unit.x,
                    y: unit.y,
                },
                w,
                h,
            );
            if distance(near) == 0. && fits(round, zone, near, (w, h), patch) {
                return Some((near, turn));
            }
            for row in 0..=((zone.height - h) / 10.) as i32 {
                let y = zone.y + h / 2. + f64::from(row) * 10.;
                if (unit.y - y).abs() >= min {
                    continue;
                }
                for col in 0..=((zone.width - w) / 10.) as i32 {
                    let pos = Position {
                        x: zone.x + w / 2. + f64::from(col) * 10.,
                        y,
                    };
                    let d = distance(pos);
                    if d < min && fits(round, zone, pos, (w, h), patch) {
                        min = d;
                        best = Some((pos, turn));
                    }
                }
            }
        }
    }
    best
}

fn find_varied_placements(
    round: &RoundSnapshot,
    own_side: Side,
    round_number: u32,
    raw_footprint: (f64, f64),
    rotated: bool,
    limit: usize,
    patch: &PatchData,
) -> Vec<(&'static str, Position)> {
    let dir = match own_side {
        Side::South => -1.0,
        Side::North => 1.0,
    };
    let main = main_zone(own_side);
    let mut anchors = vec![];
    for (name, y) in [("Frontline", 50.), ("Midline", 140.), ("Backline", 240.)] {
        let positions =
            [0., -80., 80., -160., 160., -220., 220.].map(|x| Position { x, y: dir * y });
        anchors.push((name, main, positions.to_vec(), false));
    }
    if round_number >= FLANK_OPENS_IN_ROUND {
        let [left, right] = flank_zones(own_side);
        for (name, x, zone) in [("Flank left", -330., left), ("Flank right", 330., right)] {
            anchors.push((
                name,
                zone,
                [80., 160., 240.]
                    .map(|y| Position { x, y: -dir * y })
                    .to_vec(),
                true,
            ));
        }
    }
    let mut out = Vec::with_capacity(limit);
    for (label, zone, candidates, in_flank) in anchors {
        if out.len() >= limit {
            break;
        }
        let dims = effective_dimensions(raw_footprint, rotated, in_flank);
        if let Some(pos) = candidates
            .into_iter()
            .map(|p| grid(p, dims.0, dims.1))
            .find(|&p| fits(round, zone, p, dims, patch))
        {
            out.push((label, pos));
        }
    }
    out
}

fn apply_buy(
    round: &RoundSnapshot,
    d: &Decision,
    unit: &PatchUnit,
    pos: Position,
    cost: u32,
    patch: &PatchData,
    tag: &str,
) -> Option<RoundSnapshot> {
    let mut next = round.clone();
    next.outcome = None;
    let own = next.players.get_mut(d.own_id())?;

    // Carry over any techs already researched for this unit type.
    let mut tech_ids: Vec<String> = Vec::new();
    for existing in own.units.iter().filter(|u| u.unit_id == unit.id) {
        for tid in &existing.tech_ids {
            if !tech_ids.contains(tid) {
                tech_ids.push(tid.clone());
            }
        }
    }

    let squad = BoardUnit {
        item_ids: vec![],
        sell_supply: None,
        instance_id: format!("decision-{tag}-{}", own.units.len()),
        unit_id: unit.id.clone(),
        level: d.availability.shop.get(&unit.id).map_or(1, |p| p.level),
        x: pos.x,
        y: pos.y,
        orientation: None,
        position_known: true,
        tech_ids,
        item_id: None,
        status: UnitStatus::New,
    };

    if !own.unlocked_units.iter().any(|id| id == &unit.id) {
        own.unlocked_units.push(unit.id.clone());
    }
    own.estimated_army_value += unit_value(&squad, patch);
    own.deployments_used = own.deployments_used.saturating_add(1);
    own.supply_spent += f64::from(cost);
    if let Some(avail) = own.supply_available.as_mut() {
        *avail = (*avail - f64::from(cost)).max(0.0);
    }
    own.units.push(squad);
    Some(next)
}

fn generate_upgrades(
    round: &RoundSnapshot,
    d: &Decision,
    budget: u32,
    patch: &PatchData,
) -> Vec<SimplePlay> {
    let own_id = d.own_id();
    if d.round.round_number < 2 {
        return Vec::new();
    }
    let Some(own) = round.players.get(own_id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, squad) in own.units.iter().enumerate() {
        if d.availability
            .full_xp
            .as_ref()
            .is_some_and(|indices| !indices.contains(&idx))
        {
            continue;
        }
        if matches!(squad.status, UnitStatus::New | UnitStatus::Upgraded)
            || squad.level >= MAX_UNIT_LEVEL
        {
            continue;
        }
        let Some(unit) = patch.unit(&squad.unit_id) else {
            continue;
        };
        if !unit.cost.is_finite() || unit.cost <= 0.0 {
            continue;
        }
        let wearing = squad
            .item_id
            .as_ref()
            .and_then(|id| d.availability.equipment.get(id))
            .copied()
            .unwrap_or(0);
        let upgrade_cost = (d
            .availability
            .shop
            .get(&unit.id)
            .map_or((unit.cost * 0.5).round() as i32, |p| p.upgrade)
            + wearing)
            .max(0) as u32;
        if upgrade_cost > budget {
            continue;
        }
        let mut next = round.clone();
        next.outcome = None;
        if let Some(next_own) = next.players.get_mut(own_id)
            && let Some(target) = next_own.units.get_mut(idx)
        {
            let before_val = unit_value(target, patch);
            target.level += 1;
            target.status = UnitStatus::Upgraded;
            let after_val = unit_value(target, patch);
            next_own.estimated_army_value += after_val - before_val;
            next_own.supply_spent += f64::from(upgrade_cost);
            if let Some(avail) = next_own.supply_available.as_mut() {
                *avail = (*avail - f64::from(upgrade_cost)).max(0.0);
            }
            out.push(SimplePlay {
                label: format!(
                    "Upgrade {} (Lv {} at {}, {} · check XP)",
                    unit.name, target.level, target.x, target.y
                ),
                cost: upgrade_cost,
                round: next,
            });
        }
    }
    out
}

fn generate_techs(
    round: &RoundSnapshot,
    d: &Decision,
    budget: u32,
    patch: &PatchData,
    loadout: Option<&tb_analysis::live_calc::LiveLoadout>,
) -> Vec<SimplePlay> {
    let own_id = d.own_id();
    let Some(own) = round.players.get(own_id) else {
        return Vec::new();
    };
    let mut deployed_techs: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for squad in &own.units {
        let entry = deployed_techs.entry(squad.unit_id.as_str()).or_default();
        for tid in &squad.tech_ids {
            entry.insert(tid.as_str());
        }
    }

    let mut out = Vec::new();
    for (unit_id, owned_techs) in deployed_techs {
        if owned_techs.len() >= MAX_TECHS_PER_UNIT {
            continue;
        }
        let Some(unit) = patch.unit(unit_id) else {
            continue;
        };
        let step_surcharge = (owned_techs.len() as u32).saturating_mul(TECH_STEP_COST);
        for (tech_id, tech) in &unit.techs {
            if loadout
                .is_some_and(|map| !tb_analysis::live_calc::tech_is_equipped(map, unit_id, tech_id))
            {
                continue;
            }
            if owned_techs.contains(tech_id.as_str()) {
                continue;
            }
            let Some(base_cost) = tech.cost.filter(|c| c.is_finite() && *c >= 0.0) else {
                continue;
            };
            let Some(cost) = (base_cost.round() as u32).checked_add(step_surcharge) else {
                continue;
            };
            let cost =
                cost.saturating_add_signed(d.availability.shop.get(unit_id).map_or(0, |p| p.tech));
            if cost > budget {
                continue;
            }
            let mut next = round.clone();
            next.outcome = None;
            if let Some(next_own) = next.players.get_mut(own_id) {
                for squad in next_own.units.iter_mut().filter(|u| u.unit_id == unit_id) {
                    if !squad.tech_ids.iter().any(|t| t == tech_id) {
                        squad.tech_ids.push(tech_id.clone());
                        if squad.status != UnitStatus::New {
                            squad.status = UnitStatus::Teched;
                        }
                    }
                }
                next_own.supply_spent += f64::from(cost);
                if let Some(avail) = next_own.supply_available.as_mut() {
                    *avail = (*avail - f64::from(cost)).max(0.0);
                }
                out.push(SimplePlay {
                    label: format!("Tech {}: {}", unit.name, tech.name),
                    cost,
                    round: next,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tb_domain::{
        FightResult, MatchMeta, MatchResult, OutcomeSource, PlayerMeta, PlayerRoundOutcome,
        RoundOutcome,
    };

    use tb_analysis::live_calc::LiveSquadInput;

    fn empty_player(id: &str) -> PlayerRoundState {
        PlayerRoundState {
            checkpoint: Default::default(),
            player_id: id.to_owned(),
            specialist_id: None,
            active_officer_ids: Vec::new(),
            supply_spent: 0.0,
            checkpoint_supply: Some(400.0),
            supply_available: Some(400.0),
            estimated_army_value: 0.0,
            deployments_used: 0,
            reactor_hp: Some(4000),
            unlocked_units: Vec::new(),
            active_spells: Vec::new(),
            tower_upgrades: Vec::new(),
            devices: Vec::new(),
            units: Vec::new(),
            removed_units: Vec::new(),
            actions: Vec::new(),
        }
    }

    fn base_decision(round_number: u32, supply: u32, slots: u8) -> Decision {
        let mut players = BTreeMap::new();
        players.insert("p1".to_owned(), empty_player("p1"));
        players.insert("p2".to_owned(), empty_player("p2"));
        Decision {
            round: RoundSnapshot {
                round_number,
                players,
                outcome: Some(RoundOutcome {
                    source: OutcomeSource::FightResultList,
                    players: vec![PlayerRoundOutcome {
                        player_id: "p1".to_owned(),
                        result: Some(FightResult::Win),
                        reactor_hp_before: Some(4000),
                        reactor_hp_after: Some(4000),
                        damage_dealt: Some(200),
                        alive_mech_count: Some(5),
                        fight: None,
                    }],
                }),
            },
            blue: "p1".to_owned(),
            red: "p2".to_owned(),
            map_id: Some(1001),
            availability: Default::default(),
            loadouts: None,
            own_blue: true,
            supply,
            slots,
            inferred: false,
        }
    }

    #[test]
    fn first_play_is_save_and_outcomes_are_stripped() {
        let patch = PatchData::bundled();
        let d = base_decision(1, 200, 2);
        let plays = generate(&d, patch).expect("valid decision");
        assert!(!plays.is_empty());
        assert_eq!(plays[0].label, "Save");
        assert_eq!(plays[0].cost, 0);
        assert_eq!(plays[0].round.players, d.round.players);
        assert!(plays.iter().all(|p| p.round.outcome.is_none()));
    }

    #[test]
    fn rejects_invalid_inputs() {
        let patch = PatchData::bundled();

        let mut d0 = base_decision(0, 200, 2);
        assert!(generate(&d0, patch).is_err());

        d0 = base_decision(1, 200, 2);
        d0.map_id = Some(9999);
        assert!(generate(&d0, patch).is_err());

        let mut d_same = base_decision(1, 200, 2);
        d_same.red = d_same.blue.clone();
        assert!(generate(&d_same, patch).is_err());

        let mut d_nan = base_decision(1, 200, 2);
        d_nan
            .round
            .players
            .get_mut("p1")
            .unwrap()
            .units
            .push(BoardUnit {
                item_ids: vec![],
                sell_supply: None,
                instance_id: "u1".to_owned(),
                unit_id: "101".to_owned(),
                level: 1,
                x: f64::NAN,
                y: -50.0,
                orientation: None,
                position_known: true,
                tech_ids: Vec::new(),
                item_id: None,
                status: UnitStatus::Existing,
            });
        assert!(generate(&d_nan, patch).is_err());
    }

    #[test]
    fn free_moves_preserve_new_squad_and_require_deployment_evidence() {
        let patch = PatchData::bundled();
        let mut d = base_decision(2, 400, 1);
        d.round = generate(&d, patch).unwrap().remove(1).round;
        d.supply = 0;
        d.slots = 0;
        let plays = generate(&d, patch).unwrap();
        assert!(plays.len() > 1);
        for play in &plays[1..] {
            assert_eq!(play.cost, 0);
            let mut expected = d.round.clone();
            let squad = &play.round.players["p1"].units[0];
            let original = &mut expected.players.get_mut("p1").unwrap().units[0];
            assert_ne!((original.x, original.y), (squad.x, squad.y));
            original.x = squad.x;
            original.y = squad.y;
            assert_eq!(expected, play.round);
        }
        d.round.players.get_mut("p1").unwrap().units[0].status = UnitStatus::Existing;
        assert_eq!(generate(&d, patch).unwrap().len(), 1);
    }

    #[test]
    fn enforces_slots_and_budget() {
        let patch = PatchData::bundled();
        let d = base_decision(2, 500, 0);
        let plays = generate(&d, patch).expect("valid decision");
        // No units on board and 0 slots -> only Save is legal.
        assert_eq!(plays.len(), 1);
        assert_eq!(plays[0].label, "Save");

        let d2 = base_decision(2, 300, 2);
        let plays2 = generate(&d2, patch).expect("valid decision");
        assert!(plays2.iter().all(|p| p.cost <= 300));
    }

    #[test]
    fn flanks_only_from_round_two_and_titans_only_from_round_four() {
        let patch = PatchData::bundled();

        let d1 = base_decision(1, 2000, 2);
        let plays1 = generate(&d1, patch).expect("round 1");
        assert!(
            plays1.iter().all(|p| !p.label.contains("Flank")),
            "flanks must not be generated in round 1"
        );
        for p in &plays1 {
            let own = &p.round.players["p1"];
            for u in &own.units {
                let is_titan = patch
                    .unit(&u.unit_id)
                    .is_some_and(|pu| pu.has_role("titan"));
                assert!(!is_titan, "titans must not be generated in round 1");
            }
        }

        let d2 = base_decision(2, 2000, 2);
        let plays2 = generate(&d2, patch).expect("round 2");
        assert!(
            plays2.iter().any(|p| p.label.contains("Flank")),
            "flanks should be available in round 2"
        );
    }

    #[test]
    fn upgrades_and_techs_respect_round_and_cost() {
        let patch = PatchData::bundled();
        let (unit_id, _) = patch
            .units
            .iter()
            .find(|(_, u)| u.cost <= 200.0 && u.techs.values().any(|t| t.cost.is_some()))
            .expect("bundled patch has a cheap unit with priced tech");

        let mut d1 = base_decision(1, 600, 1);
        d1.round
            .players
            .get_mut("p1")
            .unwrap()
            .units
            .push(BoardUnit {
                item_ids: vec![],
                sell_supply: None,
                instance_id: "s1".to_owned(),
                unit_id: unit_id.clone(),
                level: 1,
                x: 0.0,
                y: -100.0,
                orientation: None,
                position_known: true,
                tech_ids: Vec::new(),
                item_id: None,
                status: UnitStatus::Existing,
            });
        let plays1 = generate(&d1, patch).expect("round 1");
        assert!(
            plays1.iter().all(|p| !p.label.starts_with("Upgrade ")),
            "no upgrades in round 1"
        );
        assert!(
            plays1.iter().any(|p| p.label.starts_with("Tech ")),
            "techs should be legal on deployed units"
        );

        let mut d2 = d1;
        d2.round.round_number = 2;
        let plays2 = generate(&d2, patch).expect("round 2");
        assert!(
            plays2.iter().any(|p| p.label.starts_with("Upgrade ")),
            "upgrades should be legal in round 2"
        );
    }

    #[test]
    fn projected_positions_respect_grid_and_loadouts() {
        let patch = PatchData::bundled();
        let own = LiveSide::from_army(&[(8, 2, 1)], None);
        let enemy = LiveSide::from_army(&[(10, 2, 1)], None);
        let mut d = Decision::from_live(&own, &enemy, 2, None, Some(2), patch).unwrap();
        d.supply = 400;
        project_positions(&mut d, patch).unwrap();
        let units = &d.round.players["blue"].units;
        assert!(d.inferred);
        assert!(units.iter().all(|u| u.position_known));
        assert_ne!((units[0].x, units[0].y), (units[1].x, units[1].y));
        for p in generate(&d, patch).unwrap() {
            assert!(!p.label.contains("Tech "));
            for u in &p.round.players["blue"].units {
                let (w, h) = dimensions(u, patch);
                assert_eq!((u.x - w / 2.) % 10., 0.);
                assert_eq!((u.y - h / 2.) % 10., 0.);
            }
        }
    }

    #[test]
    fn grid_keeps_front_edge_and_behind_tower_in_both_orientations() {
        let patch = PatchData::bundled();
        let d = base_decision(3, 1000, 2);
        let mut u = generate(&d, patch)
            .unwrap()
            .into_iter()
            .find_map(|p| p.round.players["p1"].units.first().cloned())
            .unwrap();
        for rotated in [false, true] {
            u.orientation = rotated.then_some(90.);
            let (w, h) = effective_dimensions(footprint_of(&u.unit_id, patch), rotated, false);
            for (x, y) in [(0., -10. - h / 2.), (140., -180. - h / 2.)] {
                let target = grid(Position { x, y }, w, h);
                u.x = target.x;
                u.y = target.y;
                assert_eq!(
                    nearest_anchor(&d.round, false, &u, false, patch),
                    Some((target, rotated))
                );
                assert_ne!(anchor_id(target, rotated), anchor_id(target, !rotated));
            }
        }
    }

    #[test]
    fn checkpoint_wall_blocks_overlap_but_allows_touching_edges() {
        let mut d = base_decision(3, 1000, 2);
        d.round
            .players
            .get_mut("p1")
            .unwrap()
            .checkpoint
            .constructions
            .push(tb_domain::Construction {
                index: 0,
                id: 1,
                position: Position { x: 0., y: -55. },
                durability: vec![],
            });
        let fits_at = |x| {
            fits(
                &d.round,
                main_zone(Side::South),
                Position { x, y: -55. },
                (20., 10.),
                PatchData::bundled(),
            )
        };
        assert!(!fits_at(30.));
        assert!(fits_at(40.));
    }

    #[test]
    fn generated_placements_snap_to_native_grid_including_flanks() {
        let patch = PatchData::bundled();
        let d = base_decision(5, 2000, 2);
        let plays = generate(&d, patch).expect("valid decision");
        assert!(plays.len() > 64);
        for label in ["Front edge", "Behind tower", "rotated"] {
            assert!(plays.iter().any(|play| play.label.contains(label)));
        }
        let expected = |u: &tb_domain::BoardUnit| {
            let raw = footprint_of(&u.unit_id, patch);
            effective_dimensions(
                raw,
                is_rotated_orientation(u.orientation),
                is_flank_position(Position { x: u.x, y: u.y }),
            )
        };
        for play in &plays {
            for id in [&d.blue, &d.red] {
                for u in &play.round.players[id].units {
                    let (w, h) = expected(u);
                    assert_eq!(
                        (u.x - w / 2.) % 10.,
                        0.,
                        "unit {} at ({}, {}) is off the x grid in {:?}",
                        u.unit_id,
                        u.x,
                        u.y,
                        play.label
                    );
                    assert_eq!(
                        (u.y - h / 2.) % 10.,
                        0.,
                        "unit {} at ({}, {}) is off the y grid in {:?}",
                        u.unit_id,
                        u.x,
                        u.y,
                        play.label
                    );
                }
            }
        }
    }

    #[test]
    fn confirmed_actions_preserve_budget_and_do_not_leak_between_sides() {
        let patch = PatchData::bundled();
        let mut d = base_decision(5, 400, 2);
        d.round = generate(&d, patch).unwrap().remove(1).round;
        d.round.players.get_mut("p1").unwrap().units[0].status = UnitStatus::Existing;
        d.availability = Availability {
            full_xp: Some(vec![]),
            unlocks: Some(0),
            ..Default::default()
        };
        let own = &d.round.players["p1"];
        let plays = generate(&d, patch).unwrap();
        assert!(plays.iter().all(
            |p| p.round.players["p1"].unlocked_units == own.unlocked_units
                && !p.label.contains("Upgrade ")
        ));
        assert_eq!(
            plays
                .iter()
                .filter(|p| p.label.starts_with("Deploy "))
                .count(),
            3
        );
        d.availability.full_xp = Some(vec![0]);
        assert!(
            generate(&d, patch)
                .unwrap()
                .iter()
                .any(|p| p.label.starts_with("Upgrade "))
        );
        d.availability.recovery = Some((0, 400));
        d.supply = 0;
        let plays = generate(&d, patch).unwrap();
        assert!(
            plays
                .iter()
                .any(|p| p.label.starts_with("Recover ") && p.round.players["p1"].units.is_empty())
        );
        assert!(
            plays
                .iter()
                .any(|p| p.label.contains("+ Buy") && p.cost == 0)
        );
        assert!(
            plays
                .iter()
                .all(|p| p.round.players["p2"] == d.round.players["p2"])
        );
        d.availability = Availability {
            redeploy: Some(0),
            ..Default::default()
        };
        assert!(
            generate(&d, patch)
                .unwrap()
                .iter()
                .any(|p| p.label.starts_with("Redeploy "))
        );
        for id in ["100002", "1500001", "300001"] {
            d.availability = Availability {
                ready_skill: Some(id.into()),
                ..Default::default()
            };
            let cast = generate(&d, patch).unwrap().remove(1);
            let skill = &cast.round.players["p1"].active_spells[0];
            assert_eq!(skill.id, id);
            assert_eq!(
                skill.additional_positions.len(),
                match id {
                    "100002" => 1,
                    "1500001" => 2,
                    _ => 0,
                }
            );
        }
    }

    #[test]
    fn device_limit_and_interceptor_collision() {
        let patch = PatchData::bundled();
        let mut d = base_decision(3, 400, 2);
        d.round = generate(&d, patch).unwrap().remove(1).round;
        let device = generate(&d, patch)
            .unwrap()
            .into_iter()
            .find(|p| p.label.contains("Missile Interceptor"))
            .unwrap()
            .round
            .players["p1"]
            .devices[0]
            .clone();
        d.round.players.get_mut("p1").unwrap().devices = vec![device.clone(); 8];
        assert!(!fits(
            &d.round,
            main_zone(Side::South),
            device.position.unwrap(),
            (10., 10.),
            patch
        ));
        assert!(
            !generate(&d, patch)
                .unwrap()
                .iter()
                .any(|p| p.label.starts_with("Deploy "))
        );
    }

    #[test]
    fn constructors_from_live_and_replay_work() {
        let patch = PatchData::bundled();
        let own = LiveSide {
            squads: vec![LiveSquadInput {
                unit_id: 101,
                level: 1,
                position: Some((0.0, -80.0)),
                estimated: false,
                item_id: None,
            }],
            remaining_supply: Some(300),
            ..LiveSide::default()
        };
        let enemy = LiveSide::default();
        let live_d =
            Decision::from_live(&own, &enemy, 2, Some(1001), None, patch).expect("live decision");
        assert_eq!(live_d.supply, 300);
        assert_eq!(live_d.slots, ESTIMATED_DEPLOYMENT_SLOTS as u8);
        assert!(live_d.inferred);
        assert!(live_d.round.outcome.is_none());

        let base = base_decision(2, 400, 2);
        let snapshot = MatchSnapshot {
            schema_version: tb_domain::SCHEMA_VERSION.to_owned(),
            meta: MatchMeta {
                file_name: "test.grbr".to_owned(),
                game_version: Some("2379".to_owned()),
                catalog_version: Some(patch.version.clone()),
                battle_id: None,
                played_at: None,
                map_id: Some("1001".to_owned()),
                battle_info: None,
                mode: MatchMode::OneVsOne,
                players: vec![
                    PlayerMeta {
                        id: "p1".to_owned(),
                        name: "Blue".to_owned(),
                        team: None,
                        mmr: None,
                        mmr_delta: None,
                        is_ranked: None,
                    },
                    PlayerMeta {
                        id: "p2".to_owned(),
                        name: "Red".to_owned(),
                        team: None,
                        mmr: None,
                        mmr_delta: None,
                        is_ranked: None,
                    },
                ],
                result: MatchResult {
                    winner_player_ids: Vec::new(),
                    conceded_by: None,
                    settled: false,
                },
                problems: Vec::new(),
                unknown_ids: Vec::new(),
                warnings: Vec::new(),
            },
            rounds: vec![base.round],
        };
        let replay_d =
            Decision::from_replay_round(&snapshot, 2, "p1", None, None).expect("replay decision");
        assert_eq!(replay_d.supply, 400);
        assert!(replay_d.inferred);
        assert!(replay_d.round.outcome.is_none());
    }
}
