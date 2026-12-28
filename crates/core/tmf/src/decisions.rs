//! Only opening observations are policy inputs. Offers and commands carry labels.
use serde_json::{Value as V, json};

use crate::{error::Result, schema::Tables};
use tb_actions::atomic::{AtomicKind as Kind, DeploymentPlan, Step};
use tb_combat::planning::{self, Action, Decisions, Plan, ReinforceChoice, SkillTarget, Turn};

fn offer_id(choice: ReinforceChoice) -> i32 {
    match choice {
        ReinforceChoice::Card(id) => id,
        ReinforceChoice::Refund(amount) => -amount,
    }
}

pub(crate) fn opening(t: &mut Tables, id: &str, game: &Decisions) {
    for (side, seat) in game.seats.iter().enumerate() {
        for (slot, offer) in seat.offers.iter().enumerate() {
            let chosen = seat.chosen == Some(slot as i32);
            t[8].push(json!({"match_id":id,"round":0,"side":side,"offer_kind":"starting_pack","slot_idx":slot,"offer_id":offer.team,"specialist_id":offer.specialist,"supply_cost":0,"chosen":chosen}));
            if chosen {
                t[10].push(json!({"match_id":id,"round":0,"side":side,"step_idx":0,"action_type":Kind::PickCard,"target_unit_or_tech_id":offer.team,"rotated":false,"payload":json!({"slot":slot,"specialist":offer.specialist}).to_string()}));
                finish(t, id, 0, side, 1, false);
            }
        }
    }
}

fn finish(t: &mut Tables, id: &str, round: i32, side: usize, idx: usize, concede: bool) {
    t[10].push(json!({"match_id":id,"round":round,"side":side,"step_idx":idx,"action_type":Kind::EndTurn,"rotated":false,"payload":json!({"concede":concede}).to_string()}));
}

fn step(action: &Action, side: usize, before: &Plan, after: &Plan) -> Result<V> {
    use Action::*;
    let mut target = None;
    let mut squad = None;
    let mut pos = None;
    let mut rotated = false;
    let kind = match action {
        ChooseAdvanceTeam { .. } | Concede => return Err("unexpected opening or concession".into()),
        ChooseReinforceItem { id, .. } => {
            target = Some(offer_id(*id));
            Kind::PickCard
        }
        UnlockUnit { unit } => {
            target = Some(*unit);
            Kind::UnlockUnit
        }
        BuyUnit { unit, .. } => {
            let index = before.state.next_index.unit;
            let created = after
                .state
                .active_units()
                .find(|u| u.index == index)
                .ok_or("missing bought squad")?;
            squad = Some(index);
            target = Some(*unit);
            pos = created.position;
            rotated = created.rotated.unwrap_or(false);
            Kind::BuyPlace
        }
        MoveUnit {
            index,
            position,
            rotated: r,
        } => {
            squad = Some(*index);
            pos = Some(*position);
            rotated = *r;
            Kind::Move
        }
        UpgradeUnit { index } => {
            squad = Some(*index);
            Kind::Upgrade
        }
        UpgradeTechnology { tech, .. } => {
            target = Some(*tech);
            Kind::Tech
        }
        UseEquipment { index, equipment } => {
            squad = Some(*index);
            target = Some(*equipment);
            Kind::EquipItem
        }
        ActiveBlueprint { id }
        | ActiveEnergyTowerSkill { skill: id }
        | StrengthenTower { tower: id } => {
            target = Some(*id);
            Kind::TowerBuff
        }
        ReleaseContraption {
            contraption,
            position,
        } => {
            target = Some(*contraption);
            pos = Some(*position);
            Kind::Device
        }
        ReleaseCommanderSkill {
            id, target: aim, ..
        } => {
            target = Some(*id);
            match aim {
                SkillTarget::Unit(index) => squad = Some(*index),
                SkillTarget::Area(points) => pos = points.first().copied(),
                SkillTarget::Construction(_) => {}
            }
            if *id == 900001 {
                Kind::Sell
            } else {
                Kind::Spell
            }
        }
    };
    let sign = if side == 0 { 1 } else { -1 };
    let world = pos.map(|p| tb_domain::Position {
        x: f64::from(sign * p.x),
        y: f64::from(sign * p.y),
    });
    let anchor = world
        .filter(|_| matches!(kind, Kind::BuyPlace | Kind::Move))
        .map(|p| tb_actions::anchor_id(p, rotated));
    Ok(
        json!({"action_type":kind,"target_unit_or_tech_id":target,"target_squad_uid":squad.map(|i|2*i+side as i32),"x":world.map(|p|p.x),"y":world.map(|p|p.y),"rotated":rotated,"anchor_id":anchor,"snap_distance_m":anchor.map(|_|0.),"payload":serde_json::to_string(action)?}),
    )
}

pub(crate) fn append(
    t: &mut Tables,
    id: &str,
    game: &Decisions,
    turn: &Turn,
    original: Option<&V>,
) -> Result<()> {
    // States and commands serialize through the active rule catalog.
    tb_combat::scope(|| append_scoped(t, id, game, turn, original))
}

fn append_scoped(
    t: &mut Tables,
    id: &str,
    game: &Decisions,
    turn: &Turn,
    original: Option<&V>,
) -> Result<()> {
    let round = turn.round;
    let offers = turn.state.reinforce_offers.as_ref();
    for (side, (own, enemy, actions)) in [
        (&turn.state.blue, &turn.state.red, &turn.actions.blue),
        (&turn.state.red, &turn.state.blue, &turn.actions.red),
    ]
    .into_iter()
    .enumerate()
    {
        let seat = &game.seats[side];
        let mut plan = Plan::new(own.clone(), side == 1, offers, &seat.loadout);
        // Upgrading historical rules can increase supply based on later actions.
        // Never feed that projection back into the observed decision state.
        let supply = original.map_or(json!(own.supply), |r| r["supply"][side].clone());
        let mut state = serde_json::to_value(own)?;
        let fields = state.as_object_mut().ok_or("invalid side")?;
        fields.remove("random_state");
        fields.remove("reinforce_choice");
        fields.remove("supply");
        if let Some(raw) = original {
            state = raw["context"][side].clone();
            state["units"] = raw["units"][side].clone();
        }
        // Only carried formations are public. Exclude value, XP, inventory,
        // new deliveries and all enemy commands, even when present in the archive.
        let public:Vec<_>=enemy.active_units().filter_map(|u|{
            let unit=serde_json::to_value(u).ok()?;
            if !unit["source"].is_null() && unit["source"]!="legacy"{return None}
            Some(json!({"index":unit["index"],"name":unit["name"],"level":unit["level"],"position":unit["position"],"rotated":unit["rotated"],"equipments":unit["equipments"]}))
        }).collect();
        let mask = own.unlocked_units.iter().try_fold(0u64, |m, &unit| {
            Some(m | 1u64.checked_shl(unit.try_into().ok()?)?)
        });
        t[9].push(json!({"match_id":id,"round":round,"perspective":side,"phase":"pre_decision","self_hp":own.reactor_core,"enemy_hp":enemy.reactor_core,"self_supply":supply,"self_deployments_left":plan.state.shop.buys_remaining,"self_tower_levels":own.tower_strengthen_levels,"enemy_tower_levels":enemy.tower_strengthen_levels,"self_unlocked_units_mask":mask,"active_card_ids":own.officers,"inventory":own.equipments,"tech_loadout":serde_json::to_string(&seat.loadout)?,"self_state":state.to_string(),"visible_enemy_units":serde_json::to_string(&public)?}));
        if let Some(offers) = offers {
            for slot in 0..=offers.decline_index() {
                let choice = offers.choice(slot).ok_or("missing card")?;
                let oid = offer_id(choice);
                let (drop, cost) = match choice {
                    ReinforceChoice::Card(card) => planning::offer(card),
                    ReinforceChoice::Refund(n) => (false, Some(-n)),
                };
                let cost = original
                    .and_then(|r| r["reinforce_offers"][slot as usize]["cost"].as_i64())
                    .or(cost.map(i64::from));
                let chosen = actions
                    .iter()
                    .any(|a| matches!(a,Action::ChooseReinforceItem{index,..} if *index==slot));
                t[8].push(json!({"match_id":id,"round":round,"side":side,"offer_kind":if drop{"unit_drop"}else{"reinforcement_card"},"slot_idx":slot,"offer_id":oid,"supply_cost":cost,"chosen":chosen}));
            }
        }
        let expected = planning::reference(turn, side == 1)?;
        let canonical = planning::canonical(&plan, actions, &expected)?;
        let mut idx = 0;
        for action in &canonical {
            let next = plan.after(&Step::Act(action.clone()))?;
            if !matches!(action, Action::Concede) {
                let mut row = step(action, side, &plan, &next)?;
                row["match_id"] = json!(id);
                row["round"] = json!(round);
                row["side"] = json!(side);
                row["step_idx"] = json!(idx);
                t[10].push(row);
                idx += 1;
            }
            plan = next;
        }
        if plan.state != expected {
            return Err("atomic afterstate mismatch".into());
        }
        let conceded = turn.actions.blue.contains(&Action::Concede)
            || turn.actions.red.contains(&Action::Concede);
        if !conceded {
            plan.after(&Step::EndTurn)?;
        }
        finish(t, id, round, side, idx, plan.ended);
    }
    Ok(())
}

#[test]
fn decision_inputs_ignore_future_commands_and_hidden_resources() -> Result<()> {
    let bytes = include_bytes!("../../../../fixtures/replays/2409/match-clean-2409.grbr");
    let game = planning::recorded(bytes)?;
    let first = &game.turns[0];
    let mut baseline = Tables::default();
    append(&mut baseline, "fixture", &game, first, None)?;
    let mut altered = first.clone();
    altered.actions = Default::default();
    altered.state.red.supply += 999;
    altered.state.red.equipments.clear();
    altered.state.blue.random_state = [123; 4];
    let mut changed = Tables::default();
    append(&mut changed, "fixture", &game, &altered, None)?;
    assert_eq!(baseline[9][0], changed[9][0]);
    assert_ne!(baseline[10], changed[10]);
    let raw = json!({"supply":[17,42],"context":[{},{}],"units":[[],[]]});
    let mut obs = Tables::default();
    append(&mut obs, "fixture", &game, first, Some(&raw))?;
    assert_eq!(obs[9][0]["self_supply"], 17);
    assert_eq!(obs[9][1]["self_supply"], 42);
    Ok(())
}

#[test]
fn serialized_steps_replay_to_the_same_afterstate() -> Result<()> {
    let bytes = include_bytes!("../../../../fixtures/replays/2409/match-clean-2409.grbr");
    let game = planning::recorded(bytes)?;
    for turn in &game.turns {
        let mut t = Tables::default();
        append(&mut t, "fixture", &game, turn, None)?;
        for (seat, state) in [&turn.state.blue, &turn.state.red].into_iter().enumerate() {
            let mut p = Plan::new(
                state.clone(),
                seat == 1,
                turn.state.reinforce_offers.as_ref(),
                &game.seats[seat].loadout,
            );
            for row in t[10].iter().filter(|r| r["side"] == seat) {
                let payload: V = serde_json::from_str(row["payload"].as_str().unwrap())?;
                if row["action_type"] == "end_turn" {
                    if payload["concede"] == true {
                        p = p.after(&Step::Act(Action::Concede))?;
                    }
                    break;
                }
                let action = tb_combat::scope(|| Action::read_in_round(payload, turn.round))
                    .map_err(|e| e.to_string())?;
                p = p.after(&Step::Act(action))?;
            }
            assert_eq!(p.state, planning::reference(turn, seat == 1)?);
        }
    }
    Ok(())
}
