//! Per-round economy, composition and spatial metrics.

use std::collections::{BTreeMap, BTreeSet};

use tb_board::{
    BOUNDS, FLANK_OPENS_IN_ROUND, Rect, Side, TOWER_DEFENSE_RADIUS, TOWERS, flank_zones, main_zone,
};
use tb_domain::{ActionKind, BoardUnit, PatchData, PlayerRoundState, Position};

use crate::report::{
    CompositionMetrics, CompositionRole, EconomyMetrics, SpatialMetrics, TowerDefense,
};

/// Deployment slots per round when nothing else is known.
pub const ESTIMATED_DEPLOYMENT_SLOTS: u32 = 2;

/// Catalog cost scaled by level. Unknown units are worth zero.
pub fn unit_value(unit: &BoardUnit, patch: &PatchData) -> f64 {
    patch.unit(&unit.unit_id).map_or(0.0, |u| u.cost)
        * (1.0 + f64::from(unit.level.saturating_sub(1)) / 2.0)
}

/// Catalog roles plus domain, targeting and roles that researched techs add.
pub fn effective_roles(unit: &BoardUnit, patch: &PatchData) -> BTreeSet<String> {
    let mut roles = BTreeSet::new();
    if let Some(catalog) = patch.unit(&unit.unit_id) {
        roles.extend(catalog.roles.iter().cloned());
        if catalog.is_air {
            roles.insert("air".to_owned());
        }
        if catalog.can_target_air {
            roles.insert("anti-air".to_owned());
        }
    }
    for id in &unit.tech_ids {
        if let Some(tech) = patch.tech(&unit.unit_id, id) {
            roles.extend(tech.added_roles.iter().cloned());
        }
    }
    roles
}

pub fn has_role(unit: &BoardUnit, patch: &PatchData, role: CompositionRole) -> bool {
    effective_roles(unit, patch).contains(role.key())
}

/// Composition with the absolute role values behind the shares.
#[derive(Debug, Clone)]
pub struct Composition {
    pub metrics: CompositionMetrics,
    pub total: f64,
    pub values: BTreeMap<CompositionRole, f64>,
    /// False when a unit or one of its techs is missing from the catalog.
    pub roles_complete: bool,
}

pub fn composition(state: &PlayerRoundState, patch: &PatchData) -> Composition {
    let mut values: BTreeMap<CompositionRole, f64> =
        CompositionRole::ALL.iter().map(|r| (*r, 0.0)).collect();
    let (mut total, mut unknown_units, mut roles_complete) = (0.0, 0, true);
    for unit in &state.units {
        let known = patch.unit(&unit.unit_id).is_some();
        if !known {
            unknown_units += 1;
        }
        if !known
            || unit
                .tech_ids
                .iter()
                .any(|id| patch.tech(&unit.unit_id, id).is_none())
        {
            roles_complete = false;
        }
        let value = unit_value(unit, patch);
        total += value;
        let roles = effective_roles(unit, patch);
        for role in CompositionRole::ALL {
            if roles.contains(role.key()) {
                *values.entry(role).or_default() += value;
            }
        }
    }
    let shares = values
        .iter()
        .map(|(role, v)| (*role, if total > 0.0 { v / total } else { 0.0 }))
        .collect();
    Composition {
        metrics: CompositionMetrics {
            shares,
            unknown_units,
        },
        total,
        values,
        roles_complete,
    }
}

/// Tech IDs researched per unit type so far.
pub type Research = BTreeMap<String, BTreeSet<String>>;

/// Add this round's observed research. False when a tech action names no unit or tech.
pub fn record_research(research: &mut Research, state: &PlayerRoundState) -> bool {
    for unit in state.units.iter().chain(&state.removed_units) {
        research
            .entry(unit.unit_id.clone())
            .or_default()
            .extend(unit.tech_ids.iter().cloned());
    }
    let mut complete = true;
    for action in state
        .actions
        .iter()
        .filter(|a| !a.undone && a.kind == ActionKind::Tech)
    {
        match (&action.unit_id, &action.reference) {
            (Some(unit), Some(tech)) => {
                research
                    .entry(unit.clone())
                    .or_default()
                    .insert(tech.id.clone());
            }
            _ => complete = false,
        }
    }
    complete
}

#[derive(Debug, Clone)]
pub struct ResearchCosts {
    pub total: f64,
    pub by_unit: BTreeMap<String, f64>,
    /// False when a researched tech has no known price.
    pub complete: bool,
}

pub fn research_costs(research: &Research, patch: &PatchData) -> ResearchCosts {
    let (mut total, mut complete, mut by_unit) = (0.0, true, BTreeMap::new());
    for (unit, ids) in research {
        let mut value = 0.0;
        for id in ids {
            match patch.tech(unit, id).and_then(|t| t.cost) {
                Some(cost) => value += cost,
                None => complete = false,
            }
        }
        by_unit.insert(unit.clone(), value);
        total += value;
    }
    ResearchCosts {
        total,
        by_unit,
        complete,
    }
}

fn priced(kind: ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::Buy
            | ActionKind::Upgrade
            | ActionKind::Tech
            | ActionKind::Unlock
            | ActionKind::Tower
            | ActionKind::Device
            | ActionKind::Spell
    )
}

pub fn economy(
    state: &PlayerRoundState,
    previous: Option<&PlayerRoundState>,
    next: Option<&PlayerRoundState>,
    tech_value: f64,
) -> EconomyMetrics {
    let army_value = state.estimated_army_value;
    let army_value_delta = previous.map(|p| army_value - p.estimated_army_value);
    let supply_spent = state.supply_spent;
    let spend_known = state.actions.iter().all(|a| {
        a.undone || (a.kind != ActionKind::Unknown && (!priced(a.kind) || a.cost.is_some()))
    });
    let capacity = ESTIMATED_DEPLOYMENT_SLOTS;
    EconomyMetrics {
        army_value,
        army_value_delta,
        supply_spent,
        supply_efficiency: army_value_delta
            .filter(|_| supply_spent > 0.0 && spend_known)
            .map(|delta| delta / supply_spent),
        carryover_after_round: next
            .filter(|n| n.supply_available.is_none())
            .and_then(|n| n.checkpoint_supply),
        deployments_used: state.deployments_used,
        deployment_capacity: capacity,
        deployment_capacity_estimated: true,
        deployment_utilization: f64::from(state.deployments_used) / f64::from(capacity),
        tech_value,
        tech_share: if army_value + tech_value > 0.0 {
            tech_value / (army_value + tech_value)
        } else {
            0.0
        },
    }
}

/// World half: x < 0 is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Left,
    Right,
}

impl Lane {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

pub fn world_lane(x: f64) -> Lane {
    if x < 0.0 { Lane::Left } else { Lane::Right }
}

/// One half of a side's main deployment zone.
pub fn lane_region(side: Side, lane: Lane) -> Rect {
    let main = main_zone(side);
    Rect {
        x: if lane == Lane::Left { main.x } else { 0.0 },
        width: main.width / 2.0,
        ..main
    }
}

pub fn position(unit: &BoardUnit) -> Position {
    Position {
        x: unit.x,
        y: unit.y,
    }
}

/// Units with a recorded position inside the board.
pub fn positioned_units(state: &PlayerRoundState) -> Vec<&BoardUnit> {
    state
        .units
        .iter()
        .filter(|u| u.position_known && BOUNDS.contains(position(u)))
        .collect()
}

/// The flank lane of a side that `unit` stands in, if any.
pub fn flank_lane(side: Side, unit: &BoardUnit) -> Option<Lane> {
    let lane = world_lane(unit.x);
    let zone = flank_zones(side)[usize::from(lane == Lane::Right)];
    (unit.x.abs() > main_zone(side).width / 2.0 && zone.contains(position(unit))).then_some(lane)
}

/// Spatial metrics, or `None` when a nonempty board has no usable positions.
pub fn spatial(
    state: &PlayerRoundState,
    opponent: Option<&PlayerRoundState>,
    side: Side,
    round_number: u32,
    patch: &PatchData,
) -> Option<SpatialMetrics> {
    let units = positioned_units(state);
    if !state.units.is_empty() && units.is_empty() {
        return None;
    }
    let enemy = opponent.map(positioned_units).unwrap_or_default();
    let enemy_side = side.opposite();
    let flank_open = round_number >= FLANK_OPENS_IN_ROUND;
    let (mut left, mut right, mut flank) = (0.0, 0.0, 0.0);
    let (mut min_chaff, mut max_chaff) = (f64::INFINITY, f64::NEG_INFINITY);
    for unit in &units {
        let value = unit_value(unit, patch);
        if flank_open && flank_lane(side, unit).is_some() {
            flank += value;
        } else if world_lane(unit.x) == Lane::Left {
            left += value;
        } else {
            right += value;
        }
        if has_role(unit, patch, CompositionRole::Chaff) {
            min_chaff = min_chaff.min(unit.y);
            max_chaff = max_chaff.max(unit.y);
        }
    }
    let tower_defense = match opponent {
        Some(o) if o.units.is_empty() || !enemy.is_empty() => TOWERS
            .iter()
            .filter(|t| t.side == side)
            .map(|tower| TowerDefense {
                tower_id: tower.id.to_owned(),
                friendly_value: units
                    .iter()
                    .filter(|u| (tower.at.x - u.x).hypot(tower.at.y - u.y) <= TOWER_DEFENSE_RADIUS)
                    .map(|u| unit_value(u, patch))
                    .sum(),
                opposing_flank_value: if flank_open {
                    enemy
                        .iter()
                        .filter(|u| flank_lane(enemy_side, u) == Some(world_lane(tower.at.x)))
                        .map(|u| unit_value(u, patch))
                        .sum()
                } else {
                    0.0
                },
            })
            .collect(),
        _ => Vec::new(),
    };
    Some(SpatialMetrics {
        left_army_value: left,
        right_army_value: right,
        flank_army_value: flank,
        chaff_depth: min_chaff.is_finite().then_some(max_chaff - min_chaff),
        tower_defense,
    })
}
