//! Audit exported TMF atomic steps against `Plan::choices()` and `Plan::after()`.
use arrow_array::{
    Array, BooleanArray, FixedSizeBinaryArray, Int8Array, Int16Array, Int32Array, RecordBatch,
    StringArray,
};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use tb_actions::atomic::{DeploymentPlan, Step};
use tb_combat::planning::{
    self, Action, Offers, OpeningOffer, Plan, Position, SideState, SkillTarget,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone)]
struct StepRow {
    step_idx: i32,
    action_type: String,
    payload: String,
}
struct StateRow {
    self_hp: i32,
    self_supply: i32,
    self_state: String,
    tech_loadout: String,
}
#[derive(Clone)]
struct OfferRow {
    offer_kind: String,
    slot_idx: i32,
    offer_id: i32,
    specialist_id: Option<i32>,
    chosen: bool,
}
#[derive(Default)]
struct MatchData {
    states: BTreeMap<(i32, u8), StateRow>,
    offers: BTreeMap<(i32, u8), Vec<OfferRow>>,
    steps: BTreeMap<(i32, u8), Vec<StepRow>>,
}
#[derive(Default, Clone)]
struct Counters {
    matches: u64,
    rounds: u64,
    steps: u64,
    after_ok: u64,
    after_fail: u64,
    in_choices: u64,
    after_ok_missing_choices: u64,
    default_landing: u64,
    default_landing_after_ok: u64,
    opening_steps: u64,
    opening_choices_ok: u64,
    opening_after_ok: u64,
    concede_steps: u64,
    by_type: BTreeMap<String, u64>,
    after_fail_reason: BTreeMap<String, u64>,
    missing_choices_type: BTreeMap<String, u64>,
    missing_choices_after_ok: BTreeMap<String, u64>,
    missing_choices_after_ok_reason: BTreeMap<String, u64>,
    legacy_top_up_rounds: u64,
    legacy_top_up_steps: u64,
    legacy_top_up_supply: u64,
    samples: Vec<Value>,
}

fn col<'a, T: 'static>(batch: &'a RecordBatch, name: &str) -> Result<&'a T> {
    batch
        .column_by_name(name)
        .and_then(|c| c.as_any().downcast_ref::<T>())
        .ok_or_else(|| format!("missing column {name}").into())
}
fn read_steps(path: &Path, out: &mut BTreeMap<String, MatchData>) -> Result<()> {
    let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?.build()?;
    for batch in reader {
        let batch = batch?;
        let ids = col::<FixedSizeBinaryArray>(&batch, "match_id")?;
        let rounds = col::<Int16Array>(&batch, "round")?;
        let sides = col::<Int8Array>(&batch, "side")?;
        let idxs = col::<Int16Array>(&batch, "step_idx")?;
        let types = col::<StringArray>(&batch, "action_type")?;
        let payloads = col::<StringArray>(&batch, "payload")?;
        for i in 0..batch.num_rows() {
            let id = hex::encode(ids.value(i));
            out.entry(id)
                .or_default()
                .steps
                .entry((i32::from(rounds.value(i)), sides.value(i) as u8))
                .or_default()
                .push(StepRow {
                    step_idx: i32::from(idxs.value(i)),
                    action_type: types.value(i).to_owned(),
                    payload: payloads.value(i).to_owned(),
                });
        }
    }
    Ok(())
}
fn read_states(path: &Path, out: &mut BTreeMap<String, MatchData>) -> Result<()> {
    let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?.build()?;
    for batch in reader {
        let batch = batch?;
        let ids = col::<FixedSizeBinaryArray>(&batch, "match_id")?;
        let rounds = col::<Int16Array>(&batch, "round")?;
        let sides = col::<Int8Array>(&batch, "perspective")?;
        let hps = col::<Int32Array>(&batch, "self_hp")?;
        let supplies = col::<Int32Array>(&batch, "self_supply")?;
        let states = col::<StringArray>(&batch, "self_state")?;
        let loadouts = col::<StringArray>(&batch, "tech_loadout")?;
        for i in 0..batch.num_rows() {
            let id = hex::encode(ids.value(i));
            let round = i32::from(rounds.value(i));
            let side = sides.value(i) as u8;
            out.entry(id).or_default().states.insert(
                (round, side),
                StateRow {
                    self_hp: hps.value(i),
                    self_supply: supplies.value(i),
                    self_state: states.value(i).to_owned(),
                    tech_loadout: loadouts.value(i).to_owned(),
                },
            );
        }
    }
    Ok(())
}
fn read_offers(path: &Path, out: &mut BTreeMap<String, MatchData>) -> Result<()> {
    let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?.build()?;
    for batch in reader {
        let batch = batch?;
        let ids = col::<FixedSizeBinaryArray>(&batch, "match_id")?;
        let rounds = col::<Int16Array>(&batch, "round")?;
        let sides = col::<Int8Array>(&batch, "side")?;
        let kinds = col::<StringArray>(&batch, "offer_kind")?;
        let slots = col::<Int8Array>(&batch, "slot_idx")?;
        let offer_ids = col::<Int32Array>(&batch, "offer_id")?;
        let specialists = col::<Int32Array>(&batch, "specialist_id")?;
        let chosen = col::<BooleanArray>(&batch, "chosen")?;
        for i in 0..batch.num_rows() {
            let id = hex::encode(ids.value(i));
            let round = i32::from(rounds.value(i));
            let side = sides.value(i) as u8;
            out.entry(id)
                .or_default()
                .offers
                .entry((round, side))
                .or_default()
                .push(OfferRow {
                    offer_kind: kinds.value(i).to_owned(),
                    slot_idx: i32::from(slots.value(i)),
                    offer_id: offer_ids.value(i),
                    specialist_id: if specialists.is_null(i) {
                        None
                    } else {
                        Some(specialists.value(i))
                    },
                    chosen: chosen.value(i),
                });
        }
    }
    Ok(())
}

fn build_state(row: &StateRow, previous: Option<(i32, i32)>) -> Result<(SideState, (i32, i32))> {
    let mut value: Value = serde_json::from_str(&row.self_state)?;
    let obj = value.as_object_mut().ok_or("state is not an object")?;
    obj.insert("random_state".into(), json!([0, 0, 0, 0]));
    obj.insert("supply".into(), json!(row.self_supply));
    obj.entry("reactor_core")
        .or_insert_with(|| json!(row.self_hp));
    if obj.get("techs").is_some_and(Value::is_null) {
        obj.remove("techs");
    }
    if let Ok(aliases) = tb_combat::planning::CompiledCatalog::aliases() {
        fn rename_strings(value: &mut Value, map: impl Fn(&str) -> String) {
            if let Some(items) = value.as_array_mut() {
                for item in items {
                    if let Some(name) = item.as_str() {
                        *item = json!(map(name));
                    }
                }
            }
        }
        if let Some(value) = obj.get_mut("officers") {
            rename_strings(value, |name| aliases.officer(name).to_owned());
        }
        if let Some(value) = obj.get_mut("equipments") {
            rename_strings(value, |name| aliases.equipment(name).to_owned());
        }
        if let Some(value) = obj.get_mut("unlocked_units") {
            rename_strings(value, |name| aliases.unit(name).to_owned());
        }
        if let Some(value) = obj.get_mut("blueprints") {
            rename_strings(value, |name| aliases.blueprint(name).to_owned());
        }
        if let Some(value) = obj.get_mut("energy_tower_skills") {
            rename_strings(value, |name| aliases.energy_tower_skill(name).to_owned());
        }
        for key in ["units", "constructions", "contraptions", "battle_skills"] {
            if let Some(items) = obj.get_mut(key).and_then(Value::as_array_mut) {
                for item in items {
                    if let Some(name) = item.get("name").and_then(Value::as_str).map(str::to_owned)
                    {
                        let mapped = match key {
                            "units" => aliases.unit(&name).to_owned(),
                            "constructions" => aliases.construction(&name).to_owned(),
                            "contraptions" => aliases.contraption(&name).to_owned(),
                            _ => aliases.commander_skill(&name).to_owned(),
                        };
                        if let Some(slot) = item.get_mut("name") {
                            *slot = json!(mapped);
                        }
                    }
                    if key == "units"
                        && let Some(equipments) = item.get_mut("equipments")
                    {
                        rename_strings(equipments, |name| aliases.equipment(name).to_owned());
                    }
                }
            }
        }
        if let Some(techs) = obj.get_mut("techs").and_then(Value::as_object_mut) {
            let entries: Vec<(String, Value)> = techs
                .iter()
                .map(|(unit, list)| (unit.clone(), list.clone()))
                .collect();
            techs.clear();
            for (unit, list) in entries {
                let mapped_unit = aliases.unit(&unit).to_owned();
                let mapped_list: Vec<Value> = list
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .map(|item| {
                                item.as_str().map_or_else(
                                    || item.clone(),
                                    |tech| json!(aliases.technology(&mapped_unit, tech).to_owned()),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                techs.insert(mapped_unit, json!(mapped_list));
            }
        }
    }
    let max_index = |key: &str| -> i32 {
        obj.get(key)
            .and_then(Value::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("index").and_then(Value::as_i64))
                    .max()
            })
            .map_or(0, |max| i32::try_from(max + 1).unwrap_or(i32::MAX))
    };
    let (unit, contraption) = if let Some(next) = obj.get("next_index") {
        (
            next.get("unit").and_then(Value::as_i64).unwrap_or(0) as i32,
            next.get("contraption").and_then(Value::as_i64).unwrap_or(0) as i32,
        )
    } else {
        let unit = max_index("units").max(previous.map_or(0, |p| p.0));
        let contraption = max_index("contraptions").max(previous.map_or(0, |p| p.1));
        obj.insert(
            "next_index".into(),
            json!({"unit": unit, "contraption": contraption}),
        );
        (unit, contraption)
    };
    let state: SideState = serde_json::from_value(value)?;
    Ok((state, (unit, contraption)))
}

fn loadout(row: &StateRow) -> Result<BTreeMap<i32, Vec<i32>>> {
    Ok(serde_json::from_str(&row.tech_loadout)?)
}

fn build_offers(rows: &[OfferRow]) -> Option<Offers> {
    let mut rows = rows.to_vec();
    rows.sort_by_key(|row| row.slot_idx);
    if rows.is_empty() || rows[0].offer_kind == "starting_pack" {
        return None;
    }
    let mut dealt = Vec::new();
    let mut refund = 0;
    for row in rows {
        if row.offer_id < 0 {
            refund = -row.offer_id;
        } else {
            dealt.push(row.offer_id);
        }
    }
    Some(Offers { dealt, refund })
}

fn opening_offers(rows: &[OfferRow]) -> Vec<OpeningOffer> {
    let mut rows = rows.to_vec();
    rows.sort_by_key(|row| row.slot_idx);
    rows.into_iter()
        .filter_map(|row| {
            Some(OpeningOffer {
                team: row.offer_id,
                specialist: row.specialist_id?,
            })
        })
        .collect()
}

fn action_points(action: &Action) -> (Vec<Position>, Vec<Vec<Position>>) {
    let mut points = Vec::new();
    let mut areas = Vec::new();
    match action {
        Action::BuyUnit {
            position: Some(position),
            ..
        } => points.push(*position),
        Action::MoveUnit { position, .. } => points.push(*position),
        Action::ReleaseContraption { position, .. } => points.push(*position),
        Action::ReleaseCommanderSkill {
            target: SkillTarget::Area(area),
            ..
        } => areas.push(area.clone()),
        _ => {}
    }
    (points, areas)
}

fn action_name(action: &Action) -> &'static str {
    match action {
        Action::ChooseReinforceItem { .. } => "choose_reinforce_item",
        Action::ChooseAdvanceTeam { .. } => "choose_advance_team",
        Action::BuyUnit { .. } => "buy_unit",
        Action::UpgradeUnit { .. } => "upgrade_unit",
        Action::UnlockUnit { .. } => "unlock_unit",
        Action::UpgradeTechnology { .. } => "upgrade_technology",
        Action::ActiveBlueprint { .. } => "active_blueprint",
        Action::ActiveEnergyTowerSkill { .. } => "active_energy_tower_skill",
        Action::StrengthenTower { .. } => "strengthen_tower",
        Action::UseEquipment { .. } => "use_equipment",
        Action::MoveUnit { .. } => "move_unit",
        Action::ReleaseCommanderSkill { .. } => "release_commander_skill",
        Action::ReleaseContraption { .. } => "release_contraption",
        Action::Concede => "concede",
    }
}

struct StepOutcome {
    step_idx: i32,
    action_type: String,
    payload: String,
    after_ok: bool,
    after_err: Option<String>,
    in_choices: bool,
    is_default_landing: bool,
    is_concede: bool,
    special: Option<&'static str>,
}

struct RoundOutcome {
    steps: Vec<StepOutcome>,
    next_index: (i32, i32),
}

fn audit_round_steps(
    state: &SideState,
    side: u8,
    round: i32,
    offers: Option<&Offers>,
    loadout: &BTreeMap<i32, Vec<i32>>,
    rows: &[StepRow],
) -> Result<RoundOutcome> {
    let mut plan = Plan::new(state.clone(), side == 1, offers, loadout);
    enum Parsed {
        EndTurn { concede: bool },
        Act(Action),
        Error(String),
    }
    let parsed: Vec<(StepRow, Parsed)> = rows
        .iter()
        .cloned()
        .map(|row| {
            if row.action_type == "end_turn" {
                let concede = serde_json::from_str::<Value>(&row.payload)
                    .ok()
                    .and_then(|v| v.get("concede").and_then(Value::as_bool))
                    .unwrap_or(false);
                (row, Parsed::EndTurn { concede })
            } else {
                let result = serde_json::from_str::<Value>(&row.payload)
                    .map_err(|e| e.to_string())
                    .and_then(|v| Action::read_in_round(v, round).map_err(|e| e.to_string()));
                match result {
                    Ok(action) => (row, Parsed::Act(action)),
                    Err(error) => (row, Parsed::Error(error)),
                }
            }
        })
        .collect();
    let mut move_counts: BTreeMap<i32, usize> = BTreeMap::new();
    let origins: BTreeMap<i32, Position> = state
        .active_units()
        .filter_map(|u| u.position.map(|p| (u.index, p)))
        .collect();
    for (_, parsed_step) in &parsed {
        if let Parsed::Act(Action::MoveUnit { index, .. }) = parsed_step {
            *move_counts.entry(*index).or_default() += 1;
        }
    }
    let mut steps = Vec::with_capacity(parsed.len());
    for (row, parsed_step) in parsed {
        let (action_type, step, is_default_landing, is_concede) = match parsed_step {
            Parsed::Error(error) => {
                steps.push(StepOutcome {
                    step_idx: row.step_idx,
                    action_type: "parse".into(),
                    payload: row.payload,
                    after_ok: false,
                    after_err: Some(format!("parse|{error}")),
                    in_choices: false,
                    is_default_landing: false,
                    is_concede: false,
                    special: Some("parse"),
                });
                continue;
            }
            Parsed::EndTurn { concede } => {
                if concede {
                    let after = plan.after(&Step::Act(Action::Concede));
                    steps.push(StepOutcome {
                        step_idx: row.step_idx,
                        action_type: "concede".into(),
                        payload: row.payload,
                        after_ok: after.is_ok(),
                        after_err: after.err(),
                        in_choices: false,
                        is_default_landing: false,
                        is_concede: true,
                        special: Some("concede"),
                    });
                    continue;
                }
                ("end_turn".to_owned(), Step::EndTurn, false, false)
            }
            Parsed::Act(action) => {
                let default_landing = matches!(action, Action::BuyUnit { position: None, .. });
                let name = action_name(&action).to_owned();
                (name, Step::Act(action), default_landing, false)
            }
        };
        let (points, areas) = match &step {
            Step::Act(action) => action_points(action),
            Step::EndTurn => (Vec::new(), Vec::new()),
        };
        let choices = plan.choices(u32::try_from(round)?, &points, &areas);
        let in_choices = choices.contains(&step);
        let after_result = plan.after(&step);
        let after_ok = after_result.is_ok();
        let after_err = after_result.as_ref().err().cloned();
        if let Ok(next) = after_result {
            plan = next;
        }
        let special = if !after_ok || in_choices || is_default_landing {
            None
        } else {
            Some(match &step {
                Step::Act(Action::MoveUnit {
                    index, position, ..
                }) => {
                    let batch = move_counts.iter().any(|(&other, &count)| {
                        other != *index && count > 0 && origins.get(&other) == Some(position)
                    });
                    if batch {
                        "batch_dependent_move"
                    } else if move_counts.get(index).copied().unwrap_or(0) > 1 {
                        "repeated_move"
                    } else {
                        "move"
                    }
                }
                _ => "other",
            })
        };
        steps.push(StepOutcome {
            step_idx: row.step_idx,
            action_type,
            payload: row.payload,
            after_ok,
            after_err,
            in_choices,
            is_default_landing,
            is_concede,
            special,
        });
    }
    Ok(RoundOutcome {
        steps,
        next_index: (
            plan.state.next_index.unit,
            plan.state.next_index.contraption,
        ),
    })
}

fn add_round(
    counters: &mut Counters,
    build: &str,
    match_id: &str,
    round: i32,
    side: u8,
    outcome: &RoundOutcome,
) {
    for step in &outcome.steps {
        counters.steps += 1;
        *counters
            .by_type
            .entry(step.action_type.clone())
            .or_default() += 1;
        if step.is_concede {
            counters.concede_steps += 1;
        }
        if step.is_default_landing {
            counters.default_landing += 1;
        }
        if step.after_ok {
            counters.after_ok += 1;
            if step.is_default_landing {
                counters.default_landing_after_ok += 1;
            }
        } else {
            counters.after_fail += 1;
            let reason = step
                .after_err
                .clone()
                .unwrap_or_else(|| "unknown".to_owned());
            *counters
                .after_fail_reason
                .entry(format!("{}|{reason}", step.action_type))
                .or_default() += 1;
            if counters.samples.len() < 40 {
                counters.samples.push(json!({
                    "build": build,
                    "match": match_id,
                    "round": round,
                    "side": side,
                    "step_idx": step.step_idx,
                    "action_type": step.action_type,
                    "reason": reason,
                    "payload": step.payload,
                }));
            }
        }
        if step.in_choices {
            counters.in_choices += 1;
        } else if !step.is_default_landing && !step.is_concede {
            *counters
                .missing_choices_type
                .entry(step.action_type.clone())
                .or_default() += 1;
            if step.after_ok {
                counters.after_ok_missing_choices += 1;
                *counters
                    .missing_choices_after_ok
                    .entry(step.action_type.clone())
                    .or_default() += 1;
                if let Some(special) = step.special {
                    *counters
                        .missing_choices_after_ok_reason
                        .entry(special.to_owned())
                        .or_default() += 1;
                }
                if counters.samples.len() < 40 {
                    counters.samples.push(json!({
                        "build": build,
                        "match": match_id,
                        "round": round,
                        "side": side,
                        "step_idx": step.step_idx,
                        "action_type": step.action_type,
                        "reason": format!("after_ok_missing_from_choices:{:?}", step.special),
                        "payload": step.payload,
                    }));
                }
            }
        }
    }
}

fn audit_match(
    match_id: &str,
    data: &mut MatchData,
    counters: &mut Counters,
    build: &str,
) -> Result<()> {
    for steps in data.steps.values_mut() {
        steps.sort_by_key(|step| step.step_idx);
    }
    counters.matches += 1;
    let mut hints: [Option<(i32, i32)>; 2] = [None, None];
    let rounds: std::collections::BTreeSet<i32> = data
        .states
        .keys()
        .map(|(round, _)| *round)
        .chain(data.steps.keys().map(|(round, _)| *round))
        .collect();
    for round in rounds {
        for side in 0u8..2 {
            let Some(state_row) = data.states.get(&(round, side)) else {
                continue;
            };
            if round < 1 {
                continue;
            }
            counters.rounds += 1;
            let loadout = loadout(state_row)?;
            let (state, mut hint) = build_state(state_row, hints[side as usize])?;
            let offers = data
                .offers
                .get(&(round, side))
                .and_then(|rows| build_offers(rows));
            let steps = data.steps.get(&(round, side)).cloned().unwrap_or_default();
            let mut outcome =
                audit_round_steps(&state, side, round, offers.as_ref(), &loadout, &steps)?;
            // Build 2340 archives carry source supply before Mechcore's
            // compatibility top-up under current prices. Report the supplied
            // rounds separately and replay them with the minimal extra supply
            // instead of mistaking repricing for an illegal human step.
            let supply_failures = outcome
                .steps
                .iter()
                .filter(|step| {
                    step.after_err
                        .as_deref()
                        .is_some_and(|reason| reason.contains("spending more supply"))
                })
                .count();
            if build == "2340" && supply_failures > 0 {
                let mut low = 0i32;
                let mut high = 1 << 20;
                let get = |extra: i32| -> Result<RoundOutcome> {
                    let mut adjusted = state.clone();
                    adjusted.supply = adjusted.supply.saturating_add(extra);
                    audit_round_steps(&adjusted, side, round, offers.as_ref(), &loadout, &steps)
                };
                let high_outcome = get(high)?;
                let no_supply_errors = |o: &RoundOutcome| {
                    !o.steps.iter().any(|step| {
                        step.after_err
                            .as_deref()
                            .is_some_and(|reason| reason.contains("spending more supply"))
                    })
                };
                if no_supply_errors(&high_outcome) {
                    while low < high {
                        let mid = low + (high - low) / 2;
                        if no_supply_errors(&get(mid)?) {
                            high = mid;
                        } else {
                            low = mid + 1;
                        }
                    }
                    let adjusted_outcome = get(low)?;
                    if no_supply_errors(&adjusted_outcome) {
                        counters.legacy_top_up_rounds += 1;
                        counters.legacy_top_up_steps += u64::try_from(supply_failures).unwrap_or(0);
                        counters.legacy_top_up_supply += u64::try_from(low).unwrap_or(0);
                        outcome = adjusted_outcome;
                    }
                }
            }
            add_round(counters, build, match_id, round, side, &outcome);
            hint.0 = hint.0.max(outcome.next_index.0);
            hint.1 = hint.1.max(outcome.next_index.1);
            hints[side as usize] = Some(hint);
        }
    }
    for side in 0u8..2 {
        let Some(offer_rows) = data.offers.get(&(0, side)) else {
            continue;
        };
        let offers = opening_offers(offer_rows);
        if offers.is_empty() {
            continue;
        }
        let Some(round_one) = data.states.get(&(1, side)) else {
            continue;
        };
        let loadout = loadout(round_one)?;
        let (state, _) = build_state(round_one, None)?;
        let chosen_slot = offer_rows.iter().find(|r| r.chosen).map(|r| r.slot_idx);
        let core_modify = chosen_slot
            .and_then(|slot| offers.get(usize::try_from(slot).ok()?).copied())
            .and_then(|offer| offer.core_modify().ok())
            .unwrap_or(0);
        let before =
            planning::before_opening(state.reactor_core - core_modify, state.constructions);
        let mut plan = Plan::new(before, side == 1, None, &loadout).with_opening(&offers, None);
        let steps = data.steps.get(&(0, side)).cloned().unwrap_or_default();
        for row in steps {
            counters.steps += 1;
            counters.opening_steps += 1;
            if row.action_type == "pick_card" {
                let payload: Value = serde_json::from_str(&row.payload)?;
                let slot = payload.get("slot").and_then(Value::as_i64).unwrap_or(-1);
                let specialist = payload.get("specialist").and_then(Value::as_i64);
                let offer = usize::try_from(slot)
                    .ok()
                    .and_then(|slot| offers.get(slot))
                    .copied();
                let Some(offer) = offer else {
                    counters.after_fail += 1;
                    *counters
                        .after_fail_reason
                        .entry("opening_pick|unknown slot".into())
                        .or_default() += 1;
                    continue;
                };
                if specialist != Some(i64::from(offer.specialist)) {
                    counters.after_fail += 1;
                    *counters
                        .after_fail_reason
                        .entry("opening_pick|specialist mismatch".into())
                        .or_default() += 1;
                    continue;
                }
                let step = Step::Act(Action::ChooseAdvanceTeam {
                    index: i32::try_from(slot)?,
                    id: offer.team,
                    specialist: offer.specialist,
                });
                let choices = plan.choices(0, &[], &[]);
                if choices.contains(&step) {
                    counters.opening_choices_ok += 1;
                } else {
                    counters.after_ok_missing_choices += 1;
                    *counters
                        .missing_choices_after_ok
                        .entry("opening_pick".into())
                        .or_default() += 1;
                }
                match plan.after(&step) {
                    Ok(next) => {
                        counters.opening_after_ok += 1;
                        counters.after_ok += 1;
                        plan = next;
                    }
                    Err(reason) => {
                        counters.after_fail += 1;
                        *counters
                            .after_fail_reason
                            .entry(format!("opening_pick|{reason}"))
                            .or_default() += 1;
                    }
                }
            } else if row.action_type == "end_turn" {
                let step = Step::EndTurn;
                let choices = plan.choices(0, &[], &[]);
                if choices.contains(&step) {
                    counters.opening_choices_ok += 1;
                } else {
                    counters.after_ok_missing_choices += 1;
                    *counters
                        .missing_choices_after_ok
                        .entry("opening_end_turn".into())
                        .or_default() += 1;
                }
                match plan.after(&step) {
                    Ok(next) => {
                        counters.opening_after_ok += 1;
                        counters.after_ok += 1;
                        plan = next;
                    }
                    Err(reason) => {
                        counters.after_fail += 1;
                        *counters
                            .after_fail_reason
                            .entry(format!("opening_end_turn|{reason}"))
                            .or_default() += 1;
                    }
                }
            }
        }
    }
    Ok(())
}

fn part_table(dir: &Path, table: &str) -> Result<Vec<PathBuf>> {
    let exact = format!("{table}.parquet");
    let prefix = format!("{table}_part_");
    let mut files = Vec::new();
    if !dir.exists() {
        return Ok(files);
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name == exact || (name.starts_with(&prefix) && name.ends_with(".parquet")) {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

fn build_dirs(root: &Path) -> Result<BTreeMap<String, Vec<PathBuf>>> {
    let mut builds: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for source_entry in std::fs::read_dir(root)? {
        let source_entry = source_entry?;
        let source_name = source_entry.file_name().to_string_lossy().to_string();
        if !source_name.starts_with("source=") || !source_entry.file_type()?.is_dir() {
            continue;
        }
        for build_entry in std::fs::read_dir(source_entry.path())? {
            let build_entry = build_entry?;
            let build_name = build_entry.file_name().to_string_lossy().to_string();
            let Some(build) = build_name.strip_prefix("build=") else {
                continue;
            };
            if !build_entry.file_type()?.is_dir() {
                continue;
            }
            for round_entry in std::fs::read_dir(build_entry.path())? {
                let round_entry = round_entry?;
                let round_name = round_entry.file_name().to_string_lossy().to_string();
                if !round_name.starts_with("round=") || !round_entry.file_type()?.is_dir() {
                    continue;
                }
                builds
                    .entry(build.to_owned())
                    .or_default()
                    .push(round_entry.path());
            }
        }
    }
    for dirs in builds.values_mut() {
        dirs.sort();
    }
    Ok(builds)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let root = args.next().ok_or("usage: plan_audit <root>")?;
    let root = PathBuf::from(root);
    let mut by_build: BTreeMap<String, Counters> = BTreeMap::new();
    let mut total = Counters::default();
    for (build, dirs) in build_dirs(&root)? {
        let mut matches: BTreeMap<String, MatchData> = BTreeMap::new();
        for dir in &dirs {
            for path in part_table(dir, "atomic_steps")? {
                read_steps(&path, &mut matches)?;
            }
            for path in part_table(dir, "round_states")? {
                read_states(&path, &mut matches)?;
            }
            for path in part_table(dir, "round_offers")? {
                read_offers(&path, &mut matches)?;
            }
        }
        let counters = by_build.entry(build.clone()).or_default();
        for (id, mut data) in matches {
            audit_match(&id, &mut data, counters, &build)?;
        }
        eprintln!("audited {build} {} round folders", dirs.len());
    }
    for (build, counters) in &by_build {
        eprintln!("build {build}: {:?}", summary(counters));
        total.matches += counters.matches;
        total.rounds += counters.rounds;
        total.steps += counters.steps;
        total.after_ok += counters.after_ok;
        total.after_fail += counters.after_fail;
        total.in_choices += counters.in_choices;
        total.after_ok_missing_choices += counters.after_ok_missing_choices;
        total.default_landing += counters.default_landing;
        total.default_landing_after_ok += counters.default_landing_after_ok;
        total.opening_steps += counters.opening_steps;
        total.opening_choices_ok += counters.opening_choices_ok;
        total.opening_after_ok += counters.opening_after_ok;
        total.concede_steps += counters.concede_steps;
        total.legacy_top_up_rounds += counters.legacy_top_up_rounds;
        total.legacy_top_up_steps += counters.legacy_top_up_steps;
        total.legacy_top_up_supply += counters.legacy_top_up_supply;
        for (k, v) in &counters.by_type {
            *total.by_type.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &counters.after_fail_reason {
            *total.after_fail_reason.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &counters.missing_choices_type {
            *total.missing_choices_type.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &counters.missing_choices_after_ok {
            *total.missing_choices_after_ok.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &counters.missing_choices_after_ok_reason {
            *total
                .missing_choices_after_ok_reason
                .entry(k.clone())
                .or_default() += v;
        }
        if total.samples.len() < 40 {
            total.samples.extend(
                counters
                    .samples
                    .iter()
                    .take(40 - total.samples.len())
                    .cloned(),
            );
        }
    }
    println!("{}", json!(summary(&total)));
    Ok(())
}

fn summary(counters: &Counters) -> Value {
    json!({
        "matches": counters.matches,
        "rounds": counters.rounds,
        "steps": counters.steps,
        "after_ok": counters.after_ok,
        "after_fail": counters.after_fail,
        "in_choices": counters.in_choices,
        "after_ok_missing_choices": counters.after_ok_missing_choices,
        "default_landing": counters.default_landing,
        "default_landing_after_ok": counters.default_landing_after_ok,
        "opening_steps": counters.opening_steps,
        "opening_choices_ok": counters.opening_choices_ok,
        "opening_after_ok": counters.opening_after_ok,
        "concede_steps": counters.concede_steps,
        "by_type": counters.by_type,
        "after_fail_reason": counters.after_fail_reason,
        "missing_choices_type": counters.missing_choices_type,
        "missing_choices_after_ok": counters.missing_choices_after_ok,
        "missing_choices_after_ok_reason": counters.missing_choices_after_ok_reason,
        "legacy_top_up_rounds": counters.legacy_top_up_rounds,
        "legacy_top_up_steps": counters.legacy_top_up_steps,
        "legacy_top_up_supply": counters.legacy_top_up_supply,
        "samples": counters.samples,
    })
}
