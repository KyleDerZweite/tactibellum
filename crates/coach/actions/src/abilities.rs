//! Only a confirmed, ready commander skill can be spent. Card prices are not cast costs.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tb_analysis::metrics::unit_value;
use tb_board::{Side, main_zone};
use tb_domain::{ActionRef, PatchData, PlayerRoundState, Position, text};

use super::{
    Decision, Play, apply_buy, can_unlock, find_varied_placements, fits, footprint_of, grid,
    infer_own_side, select_buy_candidates_with_budget,
};

pub const AREA_SKILLS: &[&str] = &[
    "100002", "200001", "200002", "200003", "300001", "300003", "300004", "300005", "300006",
    "300007", "300016", "400002", "500002", "600002", "800001", "1200001", "1200002", "1200003",
    "1200004", "1200005", "1500001", "1500002",
];

#[derive(Clone, Debug, PartialEq)]
pub struct ShopPrice {
    pub level: u8,
    pub buy: u32,
    pub unlock: u32,
    pub upgrade: i32,
    pub tech: i32,
}

/// Inputs absent from a projected board. Applies only to the acting seat.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Availability {
    // Calculated locally by the engine. Never accept prices over IPC.
    #[serde(skip)]
    pub shop: BTreeMap<String, ShopPrice>,
    #[serde(skip)]
    pub equipment: BTreeMap<String, i32>,
    pub ready_skill: Option<String>,
    /// Confirmed Field Recovery target and displayed refund, including upgrades.
    pub recovery: Option<(usize, u32)>,
    pub redeploy: Option<usize>,
    pub unlocks: Option<u8>,
    pub full_xp: Option<Vec<usize>>,
}

pub(super) fn special(d: &Decision, patch: &PatchData, plays: &mut Vec<Play>) {
    let own = &d.round.players[d.own_id()];
    if own.units.is_empty() {
        return;
    }
    let side = infer_own_side(d);
    let sign = if side == Side::South { -1. } else { 1. };
    let focus = |state: &PlayerRoundState| {
        state
            .units
            .iter()
            .filter(|u| u.position_known)
            .max_by_key(|u| unit_value(u, patch) as u32)
            .map_or(0., |u| u.x.round().clamp(-210., 210.))
    };
    let x = focus(own);
    let enemy_x = focus(&d.round.players[d.enemy_id()]);
    if let Some(id) = &d.availability.ready_skill
        && AREA_SKILLS.contains(&id.as_str())
        && !own.active_spells.iter().any(|a| a.id == *id)
        && let Some(entry) = patch.spells.get(id)
    {
        let enemy = &d.round.players[d.enemy_id()];
        let target = enemy
            .units
            .iter()
            .filter(|u| u.position_known)
            .max_by_key(|u| unit_value(u, patch) as u32);
        let y = target.map_or(-sign * 90., |u| u.y.round().clamp(-260., 260.));
        let point = |x, y| Position { x, y };
        let points = match id.as_str() {
            "100002" | "300006" | "400002" | "500002" | "600002" => {
                vec![point(enemy_x - 80., y), point(enemy_x + 80., y)]
            }
            "200003" | "800001" => vec![point(x, sign * 100.)],
            "1500001" | "1500002" => vec![
                point(x, sign * 100.),
                point(x, sign * 40.),
                point(enemy_x, -sign * 60.),
            ],
            _ if id.starts_with("1200") => vec![point(0., -sign * 30.)],
            _ => vec![point(enemy_x, y)],
        };
        let mut round = d.round.clone();
        round.outcome = None;
        round
            .players
            .get_mut(d.own_id())
            .expect("validated decision contains the acting seat")
            .active_spells
            .push(ActionRef {
                id: id.clone(),
                name: entry.name.clone(),
                is_unknown: false,
                position: Some(points[0]),
                additional_positions: points[1..].to_vec(),
            });
        let path = points
            .iter()
            .map(|p| format!("({}, {})", p.x, p.y))
            .collect::<Vec<_>>()
            .join(" → ");
        plays.push(Play {
            label: text!("Cast {} @ {}", &entry.name, path),
            cost: 0,
            round,
        });
    }
    if let Some((index, refund)) = d.availability.recovery
        && let Some(squad) = own.units.get(index)
        && let Some(unit) = patch.unit(&squad.unit_id)
        && refund <= 10000
        && !own.active_spells.iter().any(|a| a.id == "900001")
    {
        let mut round = d.round.clone();
        round.outcome = None;
        let s = round
            .players
            .get_mut(d.own_id())
            .expect("validated decision contains the acting seat");
        s.removed_units.push(s.units.remove(index));
        s.estimated_army_value = (s.estimated_army_value - unit_value(squad, patch)).max(0.);
        let funds = d.supply.saturating_add(refund);
        s.supply_available = Some(funds.into());
        let label = text!(
            "Recover {} ({}, {}) · +{} supply",
            &unit.name,
            squad.x,
            squad.y,
            refund
        );
        plays.push(Play {
            label: label.clone(),
            cost: 0,
            round: round.clone(),
        });
        if d.slots > 0 {
            let options =
                select_buy_candidates_with_budget(d, &round.players[d.own_id()], funds, patch);
            for (buy, price) in options {
                if !can_unlock(d, &round.players[d.own_id()], buy, 0) {
                    continue;
                }
                if let Some((_, pos)) = find_varied_placements(
                    &round,
                    side,
                    d.round.round_number,
                    footprint_of(&buy.id, patch),
                    false,
                    1,
                    patch,
                )
                .first()
                    && let Some(next) = apply_buy(&round, d, buy, *pos, price, patch, "replace")
                {
                    plays.push(Play {
                        label: text!(
                            "{} + Buy {} ({}, {}) · {} supply",
                            label,
                            &buy.name,
                            pos.x,
                            pos.y,
                            price
                        ),
                        cost: price.saturating_sub(refund),
                        round: next,
                    });
                    break;
                }
            }
        }
    }
    if own.devices.len() >= 8 {
        return;
    }
    for (id, anchor, depth) in [
        ("10001", x, 110.),
        ("20001", enemy_x, 30.),
        ("30001", x, 160.),
    ] {
        let Some(device) = patch.devices.get(id) else {
            continue;
        };
        let Some(price) = device
            .cost
            .filter(|c| c.is_finite() && *c >= 0. && *c <= f64::from(d.supply))
        else {
            continue;
        };
        let Some(pos) = [0., -50., 50., -100., 100.]
            .into_iter()
            .map(|offset| {
                let p = Position {
                    x: (anchor + offset).clamp(-220., 220.),
                    y: sign * depth,
                };
                if id == "30001" { grid(p, 30., 30.) } else { p }
            })
            .find(|&p| {
                !own.devices.iter().any(|a| a.position == Some(p))
                    && (id != "30001" || fits(&d.round, main_zone(side), p, (30., 30.), patch))
            })
        else {
            continue;
        };
        let mut round = d.round.clone();
        round.outcome = None;
        let s = round
            .players
            .get_mut(d.own_id())
            .expect("validated decision contains the acting seat");
        s.devices.push(ActionRef {
            id: id.into(),
            name: device.name.clone(),
            is_unknown: false,
            position: Some(pos),
            additional_positions: vec![],
        });
        s.supply_available = Some(f64::from(d.supply) - price);
        s.supply_spent += price;
        plays.push(Play {
            label: text!("Deploy {} ({}, {})", &device.name, pos.x, pos.y),
            cost: price as u32,
            round,
        });
    }
}
