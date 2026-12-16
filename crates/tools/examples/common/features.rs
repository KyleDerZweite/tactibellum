use std::collections::{BTreeMap, BTreeSet};
use tb_analysis::metrics::unit_value;
use tb_domain::{PatchData, PlayerRoundState, RoundSnapshot};
const FLANK_X_THRESHOLD: f64 = 100.;
#[derive(Debug, Default)]
struct SideSummary {
    unit_values: BTreeMap<String, f64>,
    unit_counts: BTreeMap<String, f64>,
    total_army_value: f64,
    total_squads: f64,
    total_levels: f64,
    mean_level: f64,
    max_level: f64,
    total_techs: f64,
    unique_techs: f64,
    tech_cost: f64,
    item_count: f64,
    active_spells: f64,
    tower_upgrades: f64,
    devices: f64,
    air_value: f64,
    anti_air_value: f64,
    ground_value: f64,
    unlocked_units: f64,
    mean_forward: f64,
    frontline_forward: f64,
    backline_forward: f64,
    x_std: f64,
    y_std: f64,
    mean_abs_x: f64,
    flank_value: f64,
}

fn summarize_side(state: &PlayerRoundState, patch: &PatchData, forward_sign: f64) -> SideSummary {
    let mut s = SideSummary {
        active_spells: state.active_spells.len() as f64,
        tower_upgrades: state.tower_upgrades.len() as f64,
        devices: state.devices.len() as f64,
        unlocked_units: state.unlocked_units.len() as f64,
        ..SideSummary::default()
    };

    let mut unique_tech_set: BTreeSet<(&str, &str)> = BTreeSet::new();
    let mut xs = Vec::new();
    let mut forwards = Vec::new();

    for unit in &state.units {
        let val = unit_value(unit, patch);
        *s.unit_values.entry(unit.unit_id.clone()).or_default() += val;
        *s.unit_counts.entry(unit.unit_id.clone()).or_default() += 1.0;

        s.total_army_value += val;
        s.total_squads += 1.0;
        let lvl = f64::from(unit.level);
        s.total_levels += lvl;
        if lvl > s.max_level {
            s.max_level = lvl;
        }
        s.total_techs += unit.tech_ids.len() as f64;
        for tech_id in &unit.tech_ids {
            if unique_tech_set.insert((unit.unit_id.as_str(), tech_id.as_str()))
                && let Some(tech) = patch.tech(&unit.unit_id, tech_id)
            {
                s.tech_cost += tech.cost.unwrap_or(0.0);
            }
        }
        if unit.item_id.is_some() {
            s.item_count += 1.0;
        }
        if let Some(def) = patch.unit(&unit.unit_id) {
            if def.is_air {
                s.air_value += val;
            } else {
                s.ground_value += val;
            }
            if def.can_target_air {
                s.anti_air_value += val;
            }
        }
        if unit.position_known && unit.x.is_finite() && unit.y.is_finite() {
            let fwd = unit.y * forward_sign;
            xs.push(unit.x);
            forwards.push(fwd);
            if unit.x.abs() >= FLANK_X_THRESHOLD || fwd > 0.0 {
                s.flank_value += val;
            }
        }
    }

    s.unique_techs = unique_tech_set.len() as f64;
    if s.total_squads > 0.0 {
        s.mean_level = s.total_levels / s.total_squads;
    }

    if !forwards.is_empty() {
        let n = forwards.len() as f64;
        let mean_x = xs.iter().sum::<f64>() / n;
        let mean_fwd = forwards.iter().sum::<f64>() / n;
        s.mean_forward = mean_fwd;
        s.frontline_forward = forwards.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        s.backline_forward = forwards.iter().copied().fold(f64::INFINITY, f64::min);
        s.x_std = (xs.iter().map(|x| (x - mean_x).powi(2)).sum::<f64>() / n).sqrt();
        s.y_std = (forwards.iter().map(|y| (y - mean_fwd).powi(2)).sum::<f64>() / n).sqrt();
        s.mean_abs_x = xs.iter().map(|x| x.abs()).sum::<f64>() / n;
    }

    s
}

/// Fixed-length signed blue-minus-red feature vector derived solely from the
/// deployment board state and patch catalog (no Fast sim or outcome leakage).
///
/// Layout (`2 * patch.units.len() + 23` finite `f64` values):
/// 1. Per-unit army value diff (`patch.units` sorted by unit ID)
/// 2. Per-unit squad count diff (`patch.units` sorted by unit ID)
/// 3. 16 aggregate army, level, tech, item, spell, tower, device, role, unlock diffs
/// 4. 7 symmetric spatial diffs (forwardness, frontline, backline, x/y spread, width, flank value)
pub(super) fn extract_features(
    board: &RoundSnapshot,
    patch: &PatchData,
) -> Result<Vec<f64>, String> {
    let blue = board
        .players
        .get("0")
        .or_else(|| board.players.get("blue"))
        .ok_or_else(|| "missing blue player '0'".to_owned())?;
    let red = board
        .players
        .get("1")
        .or_else(|| board.players.get("red"))
        .ok_or_else(|| "missing red player '1'".to_owned())?;

    let b = summarize_side(blue, patch, 1.0);
    let r = summarize_side(red, patch, -1.0);

    let mut features = Vec::with_capacity(patch.units.len() * 2 + 23);

    for unit_id in patch.units.keys() {
        let bv = b.unit_values.get(unit_id).copied().unwrap_or(0.0);
        let rv = r.unit_values.get(unit_id).copied().unwrap_or(0.0);
        features.push(bv - rv);
    }
    for unit_id in patch.units.keys() {
        let bc = b.unit_counts.get(unit_id).copied().unwrap_or(0.0);
        let rc = r.unit_counts.get(unit_id).copied().unwrap_or(0.0);
        features.push(bc - rc);
    }

    features.extend_from_slice(&[
        b.total_army_value - r.total_army_value,
        b.total_squads - r.total_squads,
        b.total_levels - r.total_levels,
        b.mean_level - r.mean_level,
        b.max_level - r.max_level,
        b.total_techs - r.total_techs,
        b.unique_techs - r.unique_techs,
        b.tech_cost - r.tech_cost,
        b.item_count - r.item_count,
        b.active_spells - r.active_spells,
        b.tower_upgrades - r.tower_upgrades,
        b.devices - r.devices,
        b.air_value - r.air_value,
        b.anti_air_value - r.anti_air_value,
        b.ground_value - r.ground_value,
        b.unlocked_units - r.unlocked_units,
        b.mean_forward - r.mean_forward,
        b.frontline_forward - r.frontline_forward,
        b.backline_forward - r.backline_forward,
        b.x_std - r.x_std,
        b.y_std - r.y_std,
        b.mean_abs_x - r.mean_abs_x,
        b.flank_value - r.flank_value,
    ]);

    if features.iter().any(|v| !v.is_finite()) {
        return Err("non-finite feature value".to_owned());
    }
    Ok(features)
}
