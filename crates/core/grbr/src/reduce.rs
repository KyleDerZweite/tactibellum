//! Reduce one player's round record into the board at the start of the fight.
//!
//! `playerData` is a start-of-round checkpoint. Actions apply in source order through
//! `PAD_FinishDeploy`. An adjacent checkpoint can supply coordinates for units the actions place
//! without them.

use std::collections::{BTreeMap, HashMap, HashSet};

use tb_domain::catalog::{ReinforcementSource, officer_squad, recruit_level, unit_drop};
use tb_domain::{
    ActionKind, ActionRef, BoardUnit, Catalog, CatalogKind, PlayerRoundState, Position,
    RoundAction, UnitStatus,
};

use crate::raw::{RawAction, RawRound};
use crate::xml::{Element, index, orientation, position};

const FIELD_RECOVERY: &str = "900001";

/// Commander skill a blueprint grants.
fn blueprint_skill(id: &str) -> Option<&'static str> {
    match id {
        "1" => Some("400002"),
        "2" => Some(FIELD_RECOVERY),
        "3" => Some("1500001"),
        _ => None,
    }
}

/// Deployment actions that an unparameterized `PAD_Undo` rolls back.
fn reversible(action_type: &str) -> Option<ActionKind> {
    Some(match action_type {
        "PAD_BuyUnit" => ActionKind::Buy,
        "PAD_MoveUnit" => ActionKind::Move,
        "PAD_UnlockUnit" => ActionKind::Unlock,
        "PAD_UpgradeUnit" => ActionKind::Upgrade,
        "PAD_UpgradeTechnology" => ActionKind::Tech,
        "PAD_UseEquipment" => ActionKind::Item,
        "PAD_ReleaseContraption" => ActionKind::Device,
        "PAD_ActiveEnergyTowerSkill" | "PAD_ActiveBlueprint" | "PAD_StrengthenTower" => {
            ActionKind::Tower
        }
        "PAD_ReleaseCommanderSkill" => ActionKind::Spell,
        _ => return None,
    })
}

/// `PAD_BuyUnit` from `ns:PAD_BuyUnit`.
pub fn action_type(source_type: &str) -> &str {
    source_type.rsplit(':').next().unwrap_or(source_type)
}

/// Indexes of undone actions and of the undo actions that matched them.
fn deployment_undos(actions: &[RawAction]) -> (HashSet<usize>, HashSet<usize>) {
    let mut stack = Vec::new();
    let (mut undone, mut matched) = (HashSet::new(), HashSet::new());
    for (i, action) in actions.iter().enumerate() {
        match action_type(&action.source_type) {
            "PAD_FinishDeploy" => break,
            "PAD_Undo" => {
                if let Some(previous) = stack.pop() {
                    undone.insert(previous);
                    matched.insert(i);
                }
            }
            "PAD_ChooseAdvanceTeam" => {}
            t if reversible(t).is_some() => stack.push(i),
            // A command with unknown undo semantics breaks the chain of evidence.
            _ => stack.clear(),
        }
    }
    (undone, matched)
}

fn push(actions: &mut Vec<RoundAction>, action: RoundAction) -> usize {
    actions.push(action);
    actions.len() - 1
}

fn index_text(element: &Element, name: &str) -> Option<u64> {
    index(element.field(name))
}

fn level(recorded: Option<u64>) -> u8 {
    u8::try_from(recorded.unwrap_or(0).saturating_add(1)).unwrap_or(u8::MAX)
}

/// Resolves IDs against the catalog and records the ones it does not know.
pub trait Resolve {
    fn resolve(&mut self, kind: CatalogKind, id: &str, unit_id: Option<&str>) -> ActionRef;
}

/// Inputs and sinks for one round.
pub struct RoundContext<'a, R: Resolve> {
    pub catalog: Catalog<'a>,
    pub resolver: R,
    pub warnings: Vec<String>,
}

impl<R: Resolve> std::fmt::Debug for RoundContext<'_, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoundContext")
            .field("warnings", &self.warnings)
            .finish_non_exhaustive()
    }
}

/// Units on the board in insertion order.
#[derive(Default)]
struct Board(Vec<BoardUnit>);

impl Board {
    fn get(&self, id: &str) -> Option<&BoardUnit> {
        self.0.iter().find(|u| u.instance_id == id)
    }
    fn get_mut(&mut self, id: &str) -> Option<&mut BoardUnit> {
        self.0.iter_mut().find(|u| u.instance_id == id)
    }
    fn has(&self, id: &str) -> bool {
        self.get(id).is_some()
    }
    fn set(&mut self, unit: BoardUnit) {
        match self.get_mut(&unit.instance_id) {
            Some(existing) => *existing = unit,
            None => self.0.push(unit),
        }
    }
    fn remove(&mut self, id: &str) -> Option<BoardUnit> {
        let i = self.0.iter().position(|u| u.instance_id == id)?;
        Some(self.0.remove(i))
    }
}

/// What a checkpoint formation wears. Builds from 2367 write the fitted items in the
/// `equipments` list and leave the legacy single `EquipmentID` at `0`.
pub(crate) fn equipped_items(data: &Element) -> Vec<i32> {
    let mut ids: Vec<_> = data
        .child("equipments")
        .into_iter()
        .flat_map(|x| x.children_named("equipment"))
        .filter_map(|x| x.attr("data")?.trim().parse::<i32>().ok())
        .filter(|id| *id > 0)
        .collect();
    if ids.is_empty()
        && let Some(id) = data
            .field("EquipmentID")
            .and_then(|v| v.parse::<i32>().ok())
            .filter(|i| *i > 0)
    {
        ids.push(id)
    }
    ids
}

fn unplaced(instance_id: String, unit_id: &str, level: u8, tech_ids: Vec<String>) -> BoardUnit {
    BoardUnit {
        item_ids: vec![],
        sell_supply: None,
        instance_id,
        unit_id: unit_id.to_owned(),
        level,
        x: 0.0,
        y: 0.0,
        orientation: None,
        position_known: false,
        tech_ids,
        item_id: None,
        status: UnitStatus::New,
    }
}

fn place(unit: &mut BoardUnit, at: Position) {
    unit.x = at.x;
    unit.y = at.y;
    unit.position_known = true;
}

struct Reducer<'c, 'a, R: Resolve> {
    ctx: &'c mut RoundContext<'a, R>,
    round_number: u32,
    units: Board,
    techs: HashMap<String, Vec<String>>,
    skills: BTreeMap<u64, String>,
    next_index: u64,
    end_checkpoint: HashMap<u64, &'c Element>,
    next_skills: BTreeMap<u64, String>,
    new_placements: Vec<String>,
    recovered_levels: Vec<(String, u8)>,
}

impl<R: Resolve> Reducer<'_, '_, R> {
    fn resolve(&mut self, kind: CatalogKind, id: &str, unit_id: Option<&str>) -> ActionRef {
        self.ctx.resolver.resolve(kind, id, unit_id)
    }

    fn warn(&mut self, message: impl Into<String>) {
        self.ctx.warnings.push(message.into());
    }

    fn techs_of(&self, unit_id: &str) -> Vec<String> {
        self.techs.get(unit_id).cloned().unwrap_or_default()
    }

    /// Puts a granted skill into the first free slot. Taking the same card twice grants a
    /// second copy.
    fn add_skill(&mut self, id: &str) {
        let slot = (0..)
            .find(|slot| !self.skills.contains_key(slot))
            .unwrap_or_default();
        self.skills.insert(slot, id.to_owned());
    }

    /// A skill slot absent from the start-of-round checkpoint can be filled from the next
    /// checkpoint. The opening specialist's skill and server-side grants appear there.
    fn resolve_skill_slot(&mut self, slot: u64) -> Option<String> {
        if let Some(id) = self.skills.get(&slot) {
            return Some(id.clone());
        }
        let id = self.next_skills.get(&slot)?.clone();
        self.skills.insert(slot, id.clone());
        Some(id)
    }

    /// The slot a newly granted skill will occupy, found in the next checkpoint without
    /// reusing a slot this round already holds.
    fn next_free_skill_slot(&self, id: &str) -> Option<u64> {
        self.next_skills
            .iter()
            .find(|(slot, skill)| skill.as_str() == id && !self.skills.contains_key(slot))
            .map(|(slot, _)| *slot)
    }

    /// Some specialist and card effects spawn a squad without a buy action. Identify it only
    /// from a same-round reference that the next checkpoint confirms.
    fn recover_spawn(&mut self, instance: u64, expected_unit: Option<&str>) -> Option<String> {
        if instance < self.next_index {
            return None;
        }
        let recorded = *self.end_checkpoint.get(&instance)?;
        let unit_id = recorded.field("id")?;
        if expected_unit.is_some_and(|expected| expected != unit_id) {
            return None;
        }
        let instance_id = instance.to_string();
        self.units.set(unplaced(
            instance_id.clone(),
            unit_id,
            1,
            self.techs_of(unit_id),
        ));
        self.new_placements.push(instance_id.clone());
        if let Some(recorded_level) = index_text(recorded, "Level") {
            self.recovered_levels
                .push((instance_id.clone(), level(Some(recorded_level))));
        }
        self.next_index = instance + 1;
        self.resolve(CatalogKind::Unit, unit_id, None);
        self.warn(format!(
            "Unit #{instance_id} appeared without a deployment action and was identified from the next checkpoint."
        ));
        Some(instance_id)
    }

    /// Drops and recovered spawns have no logged coordinates. Only an adjacent checkpoint with
    /// the same unit ID and index can fill in their placement.
    fn fill_placement(&mut self, instance_id: &str) {
        let Some(recorded) = instance_id
            .parse()
            .ok()
            .and_then(|i: u64| self.end_checkpoint.get(&i).copied())
        else {
            return;
        };
        let Some(unit) = self.units.get_mut(instance_id) else {
            return;
        };
        if recorded.field("id") != Some(unit.unit_id.as_str()) {
            return;
        }
        if unit.item_ids.is_empty() {
            unit.item_ids = equipped_items(recorded);
            unit.item_id = unit.item_ids.first().map(ToString::to_string);
        }
        if let Some(at) = position(recorded.child("Position")) {
            place(unit, at);
            unit.orientation = orientation(recorded.field("IsRotate"));
        }
    }
}

fn ids<'e>(element: Option<&'e Element>, name: &'e str) -> Vec<String> {
    element
        .map(|e| e.values(name).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Reduce `round` given the previous round's state and the next round's record.
pub fn reduce_round<R: Resolve>(
    player_id: &str,
    round: &RawRound,
    previous: Option<&PlayerRoundState>,
    next: Option<&RawRound>,
    ctx: &mut RoundContext<'_, R>,
) -> PlayerRoundState {
    let checkpoint = round.checkpoint.as_ref();
    let field = |name: &str| checkpoint.and_then(|c| c.child(name));

    let mut unlocked_units: Vec<String> = Vec::new();
    let recorded = ids(field("shop").and_then(|s| s.child("unlockedUnits")), "int");
    let inherited = if field("shop").is_none() {
        previous.map(|p| p.unlocked_units.clone())
    } else {
        None
    };
    for id in recorded.into_iter().chain(inherited.unwrap_or_default()) {
        if !unlocked_units.contains(&id) {
            unlocked_units.push(id);
        }
    }
    for id in &unlocked_units {
        ctx.resolver.resolve(CatalogKind::Unit, id, None);
    }

    let mut active_officer_ids = match field("officers") {
        None => previous
            .map(|p| p.active_officer_ids.clone())
            .unwrap_or_default(),
        Some(officers) => ids(Some(officers), "int"),
    };
    let specialist_id = active_officer_ids.first().cloned();
    for id in &active_officer_ids {
        ctx.resolver.resolve(CatalogKind::Specialist, id, None);
    }

    let next_checkpoint = next
        .filter(|n| n.round_number == round.round_number + 1)
        .and_then(|n| n.checkpoint.as_ref());
    let end_checkpoint: HashMap<u64, &Element> = next_checkpoint
        .and_then(|c| c.child("units"))
        .map(|units| {
            units
                .children_named("NewUnitData")
                .filter_map(|d| Some((index_text(d, "Index")?, d)))
                .collect()
        })
        .unwrap_or_default();
    let next_officers = ids(next_checkpoint.and_then(|c| c.child("officers")), "int");
    let next_skills: BTreeMap<u64, String> = next_checkpoint
        .and_then(|c| c.child("commanderSkills"))
        .into_iter()
        .flat_map(|s| s.children_named("CommanderSkillData"))
        .filter_map(|d| Some((index_text(d, "index")?, d.field("id")?.to_owned())))
        .collect();

    let mut r = Reducer {
        ctx,
        round_number: round.round_number,
        units: Board::default(),
        techs: HashMap::new(),
        skills: BTreeMap::new(),
        next_index: checkpoint
            .and_then(|c| index_text(c, "unitIndex"))
            .unwrap_or(0),
        end_checkpoint,
        next_skills,
        new_placements: Vec::new(),
        recovered_levels: Vec::new(),
    };
    let prior_units: Vec<&BoardUnit> = previous
        .map(|p| p.units.iter().collect())
        .unwrap_or_default();
    let prior = |id: &str| prior_units.iter().find(|u| u.instance_id == id).copied();

    match field("activeTechnologies") {
        None => {
            for unit in &prior_units {
                r.techs.insert(unit.unit_id.clone(), unit.tech_ids.clone());
            }
        }
        Some(active) => {
            for data in active.children_named("UnitData") {
                let Some(unit_id) = data.field("id") else {
                    continue;
                };
                let techs: Vec<String> = data
                    .child("techs")
                    .into_iter()
                    .flat_map(|t| t.children_named("tech"))
                    .filter_map(|t| t.attr("data").map(str::trim).filter(|s| !s.is_empty()))
                    .map(str::to_owned)
                    .collect();
                for id in &techs {
                    r.resolve(CatalogKind::Tech, id, Some(unit_id));
                }
                r.techs.insert(unit_id.to_owned(), techs);
            }
        }
    }

    match field("units") {
        None => {
            for unit in &prior_units {
                r.units.set(BoardUnit {
                    status: UnitStatus::Existing,
                    ..(*unit).clone()
                });
                let next = unit.instance_id.parse::<u64>().map_or(0, |i| i + 1);
                r.next_index = r.next_index.max(next);
            }
            if round.round_number > 0 {
                r.warn("Start-of-round unit checkpoint is missing.");
            }
        }
        Some(units) => {
            for data in units.children_named("NewUnitData") {
                let (instance, unit_id) = (index_text(data, "Index"), data.field("id"));
                let (Some(instance), Some(unit_id)) = (instance, unit_id) else {
                    r.warn("A checkpoint unit has an invalid or duplicate index or no unit ID.");
                    continue;
                };
                let instance_id = instance.to_string();
                if r.units.has(&instance_id) {
                    r.warn("A checkpoint unit has an invalid or duplicate index or no unit ID.");
                    continue;
                }
                let item_ids = equipped_items(data);
                r.resolve(CatalogKind::Unit, unit_id, None);
                for item in &item_ids {
                    r.resolve(CatalogKind::Item, &item.to_string(), None);
                }
                let at = position(data.child("Position"));
                let is_new = previous.is_some()
                    && prior(&instance_id).map(|u| u.unit_id.as_str()) != Some(unit_id);
                r.units.set(BoardUnit {
                    sell_supply: data.field("SellSupply").and_then(|s| s.parse().ok()),
                    instance_id,
                    unit_id: unit_id.to_owned(),
                    level: level(index_text(data, "Level")),
                    x: at.map_or(0.0, |p| p.x),
                    y: at.map_or(0.0, |p| p.y),
                    orientation: orientation(data.field("IsRotate")),
                    position_known: at.is_some(),
                    tech_ids: r.techs_of(unit_id),
                    item_id: item_ids.first().map(ToString::to_string),
                    item_ids,
                    status: if is_new {
                        UnitStatus::New
                    } else {
                        UnitStatus::Existing
                    },
                });
                r.next_index = r.next_index.max(instance + 1);
            }
            // No command records these deliveries, but they take the round's first index.
            for (unit_id, level) in active_officer_ids
                .iter()
                .filter_map(|id| officer_squad(id, round.round_number))
            {
                let instance_id = r.next_index.to_string();
                r.next_index += 1;
                r.resolve(CatalogKind::Unit, unit_id, None);
                let techs = r.techs_of(unit_id);
                r.units
                    .set(unplaced(instance_id.clone(), unit_id, level, techs));
                r.new_placements.push(instance_id);
            }
        }
    }

    for data in field("commanderSkills")
        .into_iter()
        .flat_map(|s| s.children_named("CommanderSkillData"))
    {
        if let (Some(slot), Some(id)) = (index_text(data, "index"), data.field("id")) {
            r.skills.insert(slot, id.to_owned());
            r.resolve(CatalogKind::Spell, id, None);
        }
    }

    let mut devices: Vec<ActionRef> = Vec::new();
    for device in field("contraptions")
        .into_iter()
        .flat_map(|c| c.children_named("ContraptionData"))
    {
        if let Some(id) = device.field("id") {
            let mut reference = r.resolve(CatalogKind::Device, id, None);
            reference.position = position(device.child("position"));
            devices.push(reference);
        }
    }

    let mut actions: Vec<RoundAction> = Vec::new();
    let mut removed_units = Vec::new();
    let mut tower_upgrades = Vec::new();
    let mut releases: Vec<(usize, Option<u64>)> = Vec::new();
    let mut elite_recruitment = false;
    let mut deployments_used = 0;
    let mut finished = false;
    let (undone, matched) = deployment_undos(&round.actions);

    for (action_index, source) in round.actions.iter().enumerate() {
        let source_type = source.source_type.as_str();
        let kind_of = action_type(source_type);
        let fields = &source.fields;
        let uid = fields.field("UID");
        let instance = index(
            fields
                .child("UIDX")
                .or_else(|| fields.child("UnitIndex"))
                .and_then(Element::value),
        );
        let instance_id = instance.map(|i| i.to_string());
        let target_unit = instance_id
            .as_deref()
            .and_then(|id| r.units.get(id))
            .map(|u| u.unit_id.clone());
        let unit_details = RoundAction {
            kind: ActionKind::Unknown,
            source_type: source_type.to_owned(),
            instance_id: instance_id.clone(),
            unit_id: target_unit.clone().or_else(|| uid.map(str::to_owned)),
            reference: None,
            position: None,
            cost: None,
            undone: false,
        };
        let bare = |kind| RoundAction {
            kind,
            instance_id: None,
            unit_id: None,
            ..unit_details.clone()
        };

        if kind_of == "PAD_GiveUp" {
            push(&mut actions, bare(ActionKind::Concede));
            finished = true;
            continue;
        }
        if finished && kind_of != "PAD_FinishDeploy" {
            push(&mut actions, bare(ActionKind::Unknown));
            r.warn(format!("Action after finish: {source_type}."));
            continue;
        }
        if undone.contains(&action_index) {
            let kind = reversible(kind_of).unwrap_or(ActionKind::Unknown);
            push(
                &mut actions,
                RoundAction {
                    kind,
                    undone: true,
                    ..unit_details
                },
            );
            continue;
        }

        match kind_of {
            "PAD_Undo" => {
                push(&mut actions, bare(ActionKind::Undo));
                if !matched.contains(&action_index) {
                    r.warn("Undo has no supported preceding deployment action.");
                }
            }
            "PAD_ChooseAdvanceTeam" => {
                let reference = specialist_id
                    .as_deref()
                    .map(|id| r.resolve(CatalogKind::Specialist, id, None));
                push(
                    &mut actions,
                    RoundAction {
                        reference,
                        ..bare(ActionKind::Specialist)
                    },
                );
            }
            "PAD_BuyUnit" => {
                let Some(uid) = uid else {
                    push(&mut actions, bare(ActionKind::Buy));
                    r.warn("Buy is missing a unit ID.");
                    continue;
                };
                let id = instance.unwrap_or(r.next_index);
                let at = position(
                    fields
                        .child("position")
                        .or_else(|| fields.child("Position")),
                );
                let reference = r.resolve(CatalogKind::Unit, uid, None);
                push(
                    &mut actions,
                    RoundAction {
                        instance_id: Some(id.to_string()),
                        unit_id: Some(uid.to_owned()),
                        reference: Some(reference),
                        position: at,
                        cost: r.ctx.catalog.unit(uid).map(|u| u.cost),
                        ..bare(ActionKind::Buy)
                    },
                );
                if r.units.has(&id.to_string()) {
                    r.warn(format!("Buy references occupied unit index {id}."));
                    continue;
                }
                r.next_index = r.next_index.max(id + 1);
                let mut bought = unplaced(
                    id.to_string(),
                    uid,
                    recruit_level(&active_officer_ids, uid) + u8::from(elite_recruitment),
                    r.techs_of(uid),
                );
                if let Some(at) = at {
                    place(&mut bought, at);
                }
                bought.orientation = orientation(fields.field("IsRotate"));
                r.units.set(bought);
                r.new_placements.push(id.to_string());
                deployments_used += 1;
            }
            "PAD_MoveUnit" => {
                let moves: Vec<&Element> = fields
                    .child("moveUnitDatas")
                    .map(|m| m.children_named("MoveUnitData").collect())
                    .unwrap_or_default();
                if moves.is_empty() {
                    push(&mut actions, bare(ActionKind::Move));
                    r.warn("Move contains no unit entries.");
                }
                for entry in moves {
                    let id = index_text(entry, "unitIndex");
                    let unit_id = entry.field("unitID");
                    let at = position(entry.child("position"));
                    let specific = unit_id.filter(|u| *u != "0");
                    let found = match id {
                        Some(id) if r.units.has(&id.to_string()) => Some(id.to_string()),
                        Some(id) if specific.is_some() && at.is_some() => {
                            r.recover_spawn(id, specific)
                        }
                        _ => None,
                    };
                    if let Some(unit_id) = unit_id {
                        r.resolve(CatalogKind::Unit, unit_id, None);
                    }
                    push(
                        &mut actions,
                        RoundAction {
                            instance_id: id.map(|i| i.to_string()),
                            unit_id: unit_id.map(str::to_owned),
                            position: at,
                            ..bare(ActionKind::Move)
                        },
                    );
                    let unit = found.as_deref().and_then(|f| r.units.get_mut(f));
                    match (unit, at) {
                        (Some(unit), Some(at)) if specific.is_none_or(|s| s == unit.unit_id) => {
                            place(unit, at);
                            unit.orientation =
                                orientation(entry.field("isRotate")).or(unit.orientation);
                            if unit.status == UnitStatus::Existing {
                                unit.status = UnitStatus::Moved;
                            }
                        }
                        _ => r.warn(format!(
                            "Move cannot resolve unit index {} or its coordinates.",
                            id.map_or("?".to_owned(), |i| i.to_string())
                        )),
                    }
                }
            }
            "PAD_UnlockUnit" => {
                let Some(uid) = uid else {
                    push(&mut actions, bare(ActionKind::Unlock));
                    r.warn("Unlock is missing a unit ID.");
                    continue;
                };
                let reference = r.resolve(CatalogKind::Unit, uid, None);
                push(
                    &mut actions,
                    RoundAction {
                        unit_id: Some(uid.to_owned()),
                        reference: Some(reference),
                        cost: r.ctx.catalog.unit(uid).and_then(|u| u.unlock_cost),
                        ..bare(ActionKind::Unlock)
                    },
                );
                if !unlocked_units.iter().any(|u| u == uid) {
                    unlocked_units.push(uid.to_owned());
                }
            }
            "PAD_UpgradeUnit" => {
                let cost = target_unit
                    .as_deref()
                    .and_then(|u| r.ctx.catalog.unit(u))
                    .map(|u| u.cost / 2.0);
                push(
                    &mut actions,
                    RoundAction {
                        kind: ActionKind::Upgrade,
                        cost,
                        ..unit_details
                    },
                );
                match instance_id.as_deref().and_then(|id| r.units.get_mut(id)) {
                    Some(target) => {
                        target.level = target.level.saturating_add(1);
                        if target.status != UnitStatus::New {
                            target.status = UnitStatus::Upgraded;
                        }
                    }
                    None => r.warn(format!(
                        "Upgrade cannot resolve unit index {}.",
                        instance_id.as_deref().unwrap_or("?")
                    )),
                }
            }
            "PAD_UpgradeTechnology" => {
                let (Some(uid), Some(id)) = (uid, fields.field("TechID")) else {
                    push(&mut actions, bare(ActionKind::Tech));
                    r.warn("Technology is missing a unit or tech ID.");
                    continue;
                };
                r.resolve(CatalogKind::Unit, uid, None);
                let reference = r.resolve(CatalogKind::Tech, id, Some(uid));
                push(
                    &mut actions,
                    RoundAction {
                        unit_id: Some(uid.to_owned()),
                        reference: Some(reference),
                        cost: r.ctx.catalog.tech(uid, id).and_then(|t| t.cost),
                        ..bare(ActionKind::Tech)
                    },
                );
                let mut current = r.techs_of(uid);
                if !current.iter().any(|t| t == id) {
                    current.push(id.to_owned());
                }
                for unit in r.units.0.iter_mut().filter(|u| u.unit_id == uid) {
                    unit.tech_ids.clone_from(&current);
                    if unit.status != UnitStatus::New {
                        unit.status = UnitStatus::Teched;
                    }
                }
                r.techs.insert(uid.to_owned(), current);
            }
            "PAD_UseEquipment" => {
                let id = fields.field("EquipmentID");
                let recipient = match (&target_unit, instance) {
                    (Some(_), _) => instance_id.clone(),
                    (None, Some(instance)) => r.recover_spawn(instance, None),
                    (None, None) => None,
                };
                let recipient_unit = recipient
                    .as_deref()
                    .and_then(|id| r.units.get(id))
                    .map(|u| u.unit_id.clone());
                let reference = id
                    .filter(|id| *id != "0")
                    .map(|id| r.resolve(CatalogKind::Item, id, None));
                push(
                    &mut actions,
                    RoundAction {
                        kind: ActionKind::Item,
                        unit_id: recipient_unit.or_else(|| uid.map(str::to_owned)),
                        reference,
                        ..unit_details
                    },
                );
                match (recipient.as_deref().and_then(|id| r.units.get_mut(id)), id) {
                    (Some(unit), Some(id)) => {
                        if id == "0" {
                            unit.item_ids.clear()
                        } else if let Ok(value) = id.parse() {
                            unit.item_ids.push(value)
                        }
                        unit.item_id = unit.item_ids.first().map(ToString::to_string);
                    }
                    _ => r.warn(format!(
                        "Equipment cannot resolve its ID or unit index {}.",
                        instance_id.as_deref().unwrap_or("?")
                    )),
                }
            }
            "PAD_ReleaseContraption" => {
                let Some(id) = fields.field("ContraptionID") else {
                    push(&mut actions, bare(ActionKind::Device));
                    r.warn("Device is missing an ID.");
                    continue;
                };
                let at = position(fields.child("Position"));
                let mut reference = r.resolve(CatalogKind::Device, id, None);
                reference.position = at;
                devices.push(reference.clone());
                let cost = r.ctx.catalog.lookup(CatalogKind::Device, id, None).cost;
                push(
                    &mut actions,
                    RoundAction {
                        reference: Some(reference),
                        position: at,
                        cost,
                        ..bare(ActionKind::Device)
                    },
                );
            }
            "PAD_StrengthenTower" => {
                let Some(tower) = index_text(fields, "Index") else {
                    push(&mut actions, bare(ActionKind::Tower));
                    r.warn("Tower strengthening is missing an index.");
                    continue;
                };
                let reference = ActionRef {
                    additional_positions: Vec::new(),
                    id: format!("strengthen:{tower}"),
                    name: format!("Strengthen tower {}", tower + 1),
                    is_unknown: false,
                    position: None,
                };
                tower_upgrades.push(reference.clone());
                push(
                    &mut actions,
                    RoundAction {
                        reference: Some(reference),
                        ..bare(ActionKind::Tower)
                    },
                );
            }
            "PAD_ActiveEnergyTowerSkill" | "PAD_ActiveBlueprint" => {
                let blueprint = kind_of == "PAD_ActiveBlueprint";
                let kind = if blueprint {
                    CatalogKind::Blueprint
                } else {
                    CatalogKind::Tower
                };
                let Some(id) = fields.field(if blueprint { "ID" } else { "SkillID" }) else {
                    push(&mut actions, bare(ActionKind::Tower));
                    r.warn("Tower action is missing a skill ID.");
                    continue;
                };
                let reference = r.resolve(kind, id, None);
                if !blueprint && id == "4" {
                    elite_recruitment = true;
                }
                tower_upgrades.push(reference.clone());
                let cost = r.ctx.catalog.lookup(kind, id, None).cost;
                push(
                    &mut actions,
                    RoundAction {
                        reference: Some(reference),
                        cost,
                        ..bare(ActionKind::Tower)
                    },
                );
                if let Some(skill) = blueprint.then(|| blueprint_skill(id)).flatten()
                    && !r.skills.values().any(|held| held == skill)
                {
                    r.add_skill(skill);
                }
            }
            "PAD_ChooseReinforceItem" => {
                let Some(id) = fields.field("ID") else {
                    push(&mut actions, bare(ActionKind::Reinforcement));
                    r.warn("Reinforcement is missing an ID.");
                    continue;
                };
                if let Some((count, drop_level, unit_id)) = unit_drop(id, round.round_number)
                    .filter(|_| {
                        id.starts_with('1') || r.ctx.catalog.reinforcement_source(id).is_none()
                    })
                {
                    let reference = r.resolve(CatalogKind::Unit, unit_id, None);
                    push(
                        &mut actions,
                        RoundAction {
                            unit_id: Some(unit_id.to_owned()),
                            reference: Some(reference),
                            ..bare(ActionKind::Reinforcement)
                        },
                    );
                    for _ in 0..count {
                        let instance_id = r.next_index.to_string();
                        r.next_index += 1;
                        r.units.set(unplaced(
                            instance_id.clone(),
                            unit_id,
                            drop_level,
                            r.techs_of(unit_id),
                        ));
                        r.new_placements.push(instance_id);
                    }
                } else {
                    let reference = r.resolve(CatalogKind::Reinforcement, id, None);
                    let unknown = reference.is_unknown;
                    // An officer card carries its officer's ID and acts immediately. The
                    // next checkpoint identifies officers the catalog does not know.
                    let held = |ids: &[String]| ids.iter().filter(|held| *held == id).count();
                    let is_officer = r.ctx.catalog.reinforcement_source(id)
                        == Some(ReinforcementSource::Specialist)
                        || held(&next_officers) > held(&active_officer_ids);
                    if is_officer {
                        active_officer_ids.push(id.to_owned());
                    }
                    push(
                        &mut actions,
                        RoundAction {
                            reference: Some(reference),
                            ..bare(ActionKind::Reinforcement)
                        },
                    );
                    match r.next_free_skill_slot(id) {
                        Some(slot) => {
                            r.skills.insert(slot, id.to_owned());
                        }
                        _ if !r
                            .ctx
                            .catalog
                            .lookup(CatalogKind::Spell, id, None)
                            .is_unknown =>
                        {
                            r.add_skill(id)
                        }
                        _ if unknown && !is_officer => {
                            r.warn(format!("Unsupported reinforcement #{id}."))
                        }
                        _ => {}
                    }
                }
            }
            "PAD_ReleaseCommanderSkill" => {
                let slot = index_text(fields, "SkillIndex");
                let id = fields
                    .field("ID")
                    .filter(|id| *id != "0")
                    .map(str::to_owned)
                    .or_else(|| r.resolve_skill_slot(slot?));
                let Some(id) = id else {
                    push(&mut actions, bare(ActionKind::Spell));
                    r.warn(format!(
                        "Commander skill index {} could not be resolved.",
                        slot.map_or("?".to_owned(), |s| s.to_string())
                    ));
                    continue;
                };
                let mut reference = r.resolve(CatalogKind::Spell, &id, None);
                if id == FIELD_RECOVERY {
                    if let Some(index) = index_text(fields, "ConstructionIndex")
                        && instance.is_none()
                    {
                        push(
                            &mut actions,
                            RoundAction {
                                kind: ActionKind::Sell,
                                instance_id: Some(format!("construction:{index}")),
                                reference: Some(reference),
                                ..unit_details
                            },
                        );
                        continue;
                    }
                    push(
                        &mut actions,
                        RoundAction {
                            kind: ActionKind::Sell,
                            reference: Some(reference),
                            ..unit_details
                        },
                    );
                    match instance_id.as_deref().and_then(|id| r.units.remove(id)) {
                        Some(sold) => removed_units.push(sold),
                        None => r.warn(format!(
                            "Field Recovery cannot resolve unit index {}.",
                            instance_id.as_deref().unwrap_or("?")
                        )),
                    }
                } else {
                    let mut points = fields
                        .child("Positions")
                        .into_iter()
                        .flat_map(|p| p.children_named("MapVector"))
                        .map(|p| position(Some(p)));
                    let at = points.next().flatten();
                    reference.additional_positions = points.map_while(|point| point).collect();
                    reference.position = at;
                    let cost = r.ctx.catalog.lookup(CatalogKind::Spell, &id, None).cost;
                    let logged = push(
                        &mut actions,
                        RoundAction {
                            kind: ActionKind::Spell,
                            reference: Some(reference),
                            position: at,
                            cost,
                            ..unit_details
                        },
                    );
                    releases.push((logged, slot));
                }
            }
            "PAD_CancelReleaseCommanderSkill" => {
                let slot = index_text(fields, "SkillIndex");
                let direct = fields.field("ID").filter(|id| *id != "0");
                let found =
                    releases
                        .iter()
                        .rev()
                        .map(|(i, s)| (*i, *s))
                        .find(|&(i, release_slot)| {
                            let action = &actions[i];
                            !action.undone
                                && match direct {
                                    Some(direct) => {
                                        action.reference.as_ref().is_some_and(|r| r.id == direct)
                                    }
                                    None => slot.is_some() && slot == release_slot,
                                }
                        });
                let reference = found.and_then(|(i, _)| actions[i].reference.clone());
                push(
                    &mut actions,
                    RoundAction {
                        reference,
                        ..bare(ActionKind::Undo)
                    },
                );
                match found {
                    Some((i, _)) => actions[i].undone = true,
                    None => r.warn("Skill cancellation has no matching spell release."),
                }
            }
            "PAD_FinishDeploy" => {
                push(&mut actions, bare(ActionKind::Finish));
                finished = true;
            }
            _ => {
                push(&mut actions, bare(ActionKind::Unknown));
                r.warn(format!("Unsupported action: {source_type}."));
            }
        }
    }

    let active_spells = releases
        .iter()
        .filter(|(i, _)| !actions[*i].undone)
        .filter_map(|(i, _)| actions[*i].reference.clone())
        .collect();
    for id in std::mem::take(&mut r.new_placements) {
        if r.units.get(&id).is_some_and(|u| !u.position_known) {
            r.fill_placement(&id);
        }
    }
    for (id, recovered) in std::mem::take(&mut r.recovered_levels) {
        if let Some(unit) = r.units.get_mut(&id) {
            unit.level = recovered;
        }
    }
    let unknown_positions = r.units.0.iter().filter(|u| !u.position_known).count();
    if unknown_positions > 0 {
        r.warn(format!(
            "Ending position unavailable for {unknown_positions} unit(s)."
        ));
    }
    if r.round_number > 0 && !round.actions.is_empty() && !finished {
        r.warn("No finish-deploy action is recorded.");
    }

    let catalog = r.ctx.catalog;
    let units = std::mem::take(&mut r.units.0);
    let estimated_army_value = units
        .iter()
        .map(|unit| {
            let base = catalog.unit(&unit.unit_id).map_or(0.0, |u| u.cost);
            base + f64::from(unit.level.saturating_sub(1)) * base / 2.0
        })
        .sum();
    let checkpoint_supply = checkpoint
        .and_then(|c| index_text(c, "supply"))
        .map(|s| s as f64);
    let special_supply = checkpoint.and_then(|c| c.field("IsSpecialSupply")) == Some("true");

    PlayerRoundState {
        checkpoint: Default::default(),
        player_id: player_id.to_owned(),
        specialist_id,
        active_officer_ids,
        supply_spent: actions
            .iter()
            .filter(|a| !a.undone)
            .filter_map(|a| a.cost)
            .sum(),
        checkpoint_supply,
        supply_available: checkpoint_supply.filter(|_| special_supply),
        estimated_army_value,
        deployments_used,
        reactor_hp: checkpoint
            .and_then(|c| c.field("reactorCore"))
            .and_then(|v| v.parse().ok()),
        unlocked_units,
        active_spells,
        tower_upgrades,
        devices,
        units,
        removed_units,
        actions,
    }
}
