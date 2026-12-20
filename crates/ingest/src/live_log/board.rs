//! One player's board rebuilt from deployment `playerOps`.
//!
//! Build 2386 numbers squads by `cardIndex` in the order they join the board: the five
//! starter squads first, then each bought squad and each squad from a unit-drop
//! reinforcement. A sold squad keeps its index. Protobuf JSON omits zero fields, so a
//! missing `cardIndex`, `x`, `y` or `direction` means 0.
//!
//! Some squads join without an operation, such as officer extra units at the start of a
//! deployment. A reference past the known squads reveals them, so placeholders are inserted
//! where the round began.
//!
//! Commander skills are released by slot. The log does not list the slots, so they are
//! filled like the replay reducer does: a picked skill card or a skill blueprint takes the
//! first free slot, and a released slot nobody filled belongs to a starting skill. A
//! starting skill that is never released before a later pick can shift that later slot.

use serde::Deserialize;
use std::collections::BTreeMap;

use tb_domain::catalog::{Catalog, ReinforcementSource, unit_drop};
use tb_domain::live::{
    LiveBoard, LiveBoardSquad, LiveCommanderSkill, LiveContraption, LiveEquipment, LivePosition,
    LiveRoundPick, LiveSquad, LiveSquadSource, STARTER_SQUADS,
};

/// Board operations in one `data` entry. Each entry carries one operation.
#[derive(Debug, Default, Deserialize)]
pub(super) struct BoardOps {
    #[serde(rename = "BuyCard")]
    buy_card: Option<BuyCard>,
    #[serde(rename = "MoveMech")]
    move_mech: Option<MoveMech>,
    #[serde(rename = "UpgradeCard")]
    upgrade_card: Option<CardIndex>,
    #[serde(rename = "UpgradePassiveSkill")]
    upgrade_passive_skill: Option<PassiveSkill>,
    #[serde(rename = "SelectReinforceItem")]
    select_reinforce_item: Option<ReinforceItem>,
    #[serde(rename = "UseEquipment")]
    use_equipment: Option<UseEquipment>,
    #[serde(rename = "ReleaseContraption")]
    release_contraption: Option<Contraption>,
    #[serde(rename = "ReleaseCommanderSkill")]
    release_commander_skill: Option<CommanderSkill>,
    #[serde(rename = "UnlockUnit")]
    unlock_unit: Option<UnlockUnit>,
    #[serde(rename = "ActiveBuildSkill")]
    active_build_skill: Option<BuildSkill>,
    #[serde(rename = "ActiveResearchCenter")]
    active_research_center: Option<Id>,
    #[serde(rename = "EnhanceTower")]
    enhance_tower: Option<Tower>,
    #[serde(rename = "RollBack")]
    roll_back: Option<serde_json::Value>,
    #[serde(rename = "PrepareOver")]
    prepare_over: Option<serde_json::Value>,
}

impl BoardOps {
    /// Card indexes this operation refers to.
    fn squad_references(&self) -> Vec<usize> {
        let mut indexes = Vec::new();
        if let Some(moves) = &self.move_mech {
            indexes.extend(moves.mech_list.iter().map(|mech| mech.card_index as usize));
        }
        if let Some(upgrade) = &self.upgrade_card {
            indexes.push(upgrade.card_index as usize);
        }
        if let Some(equip) = &self.use_equipment {
            indexes.push(equip.card_index as usize);
        }
        if let Some(skill) = &self.release_commander_skill
            && let Ok(index) = usize::try_from(skill.card_index)
        {
            indexes.push(index);
        }
        indexes
    }

    /// Deployment end and other markers that a RollBack does not count.
    fn is_marker(&self) -> bool {
        self.prepare_over.is_some()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuyCard {
    card_id: u32,
    #[serde(default)]
    position: LivePosition,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveMech {
    #[serde(default)]
    mech_list: Vec<Mech>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Mech {
    card_index: u32,
    position: LivePosition,
    direction: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CardIndex {
    card_index: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct PassiveSkill {
    #[serde(rename = "cardID")]
    card_id: u32,
    #[serde(rename = "skillID")]
    skill_id: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ReinforceItem {
    #[serde(rename = "selectItemID")]
    select_item_id: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct UseEquipment {
    #[serde(rename = "equipmentID")]
    equipment_id: u32,
    #[serde(rename = "cardIndex")]
    card_index: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Contraption {
    id: u32,
    positions: Vec<LivePosition>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CommanderSkill {
    skill_index: u32,
    positions: Vec<LivePosition>,
    card_index: i32,
    construction_index: i32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct UnlockUnit {
    card_id: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct BuildSkill {
    skillid: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Id {
    id: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Tower {
    tower_index: u32,
}

/// Commander skill granted by Field Recovery's blueprint.
const FIELD_RECOVERY: u32 = 900_001;

/// Commander skill a research center blueprint grants.
fn blueprint_skill(id: u32) -> Option<u32> {
    match id {
        1 => Some(400_002),
        2 => Some(FIELD_RECOVERY),
        3 => Some(1_500_001),
        _ => None,
    }
}

/// How to reverse one applied operation.
#[derive(Debug)]
enum Undo {
    /// Index of the bought squad.
    Buy(usize),
    Move(Vec<(usize, Option<LivePosition>, u32)>),
    Upgrade(usize),
    Tech(u32),
    Unlock,
    Equip(Option<usize>),
    Contraption,
    CommanderSkill {
        round: u32,
        /// Slot this release revealed as a starting skill.
        revealed: Option<u32>,
        /// Squad this release sold with Field Recovery.
        sold: Option<usize>,
    },
    BuildSkill,
    /// Research, with the commander skill slot its blueprint filled.
    Research(Option<u32>),
    Tower,
    Reinforcement {
        squads: usize,
        picked: bool,
        /// Commander skill slot the picked card filled.
        skill: Option<u32>,
    },
    /// Placeholders inserted for squads that joined without an operation.
    Gap {
        at: usize,
        count: usize,
    },
    /// An operation this tracker ignores but RollBack can still undo.
    Nothing,
}

#[derive(Debug, Default)]
pub(super) struct BoardTracker {
    elite_specialist: bool,
    board: LiveBoard,
    /// Undo steps for this round, oldest first, with whether RollBack can undo each step.
    round: Vec<(Undo, bool)>,
    /// Squad count before this round's first operation.
    round_start: Option<usize>,
    /// Known commander skill slots. `None` is a starting skill of unknown ID.
    skills: BTreeMap<u32, Option<u32>>,
}

impl BoardTracker {
    pub(super) fn enable_elite_specialist(&mut self) {
        self.elite_specialist = true;
    }

    pub(super) fn board(&self) -> &LiveBoard {
        &self.board
    }

    pub(super) fn start_round(&mut self) {
        self.round.clear();
        self.round_start = None;
    }

    /// Take units, levels and positions from a fight report, which is authoritative.
    pub(super) fn sync_from_report(&mut self, squads: &[LiveSquad]) {
        self.ensure_starters();
        for squad in squads {
            let index = squad.index as usize;
            self.reserve(index);
            if let Some(tracked) = self.board.squads.get_mut(index) {
                tracked.unit_id = Some(squad.unit_id);
                tracked.level = squad.level;
                tracked.position = squad.position.or(tracked.position);
                tracked.direction = squad.direction;
            }
        }
        // The next round starts from the reported board.
        self.round.clear();
        self.round_start = None;
    }

    /// Seed the board from a `ResponseStageInfo` `detail.units` snapshot when joining mid-match.
    /// Any index below `unit_index` not present in `squads` was already sold.
    pub(super) fn sync_from_stage_units(&mut self, squads: &[LiveSquad], unit_index: Option<u32>) {
        self.ensure_starters();
        let max_index = squads
            .iter()
            .map(|s| s.index as usize + 1)
            .max()
            .unwrap_or(0)
            .max(unit_index.unwrap_or(0) as usize);
        if max_index > 0 {
            self.reserve(max_index - 1);
        }
        let mut present = vec![false; self.board.squads.len()];
        for squad in squads {
            let index = squad.index as usize;
            if let Some(tracked) = self.board.squads.get_mut(index) {
                tracked.unit_id = Some(squad.unit_id);
                tracked.level = squad.level;
                tracked.position = squad.position.or(tracked.position);
                tracked.direction = squad.direction;
                tracked.sold = false;
                present[index] = true;
            }
        }
        for (index, tracked) in self.board.squads.iter_mut().enumerate() {
            if !present[index] && tracked.unit_id.is_none() {
                tracked.sold = true;
            }
        }
        self.round.clear();
        self.round_start = None;
    }

    /// Fill in starter units once the starter pack is known.
    pub(super) fn set_starter_units(&mut self, units: &[u32]) {
        self.ensure_starters();
        for (squad, &unit) in self.board.squads.iter_mut().zip(units) {
            if squad.source == LiveSquadSource::Starter {
                squad.unit_id = Some(unit);
            }
        }
    }

    /// Replace this round's operations with an authoritative batch.
    pub(super) fn replace_round<'a>(
        &mut self,
        ops: impl IntoIterator<Item = &'a BoardOps>,
        round: u32,
    ) {
        while let Some((undo, _)) = self.round.pop() {
            self.undo(undo);
        }
        for op in ops {
            self.apply(op, round);
        }
    }

    pub(super) fn apply(&mut self, op: &BoardOps, round: u32) {
        if op.roll_back.is_some() {
            if let Some(last) = self.round.iter().rposition(|(_, undoable)| *undoable) {
                let (undo, _) = self.round.remove(last);
                self.undo(undo);
            }
            return;
        }
        if op.is_marker() {
            return;
        }
        self.ensure_starters();
        self.round_start.get_or_insert(self.board.squads.len());
        for index in op.squad_references() {
            self.reserve(index);
        }
        let board = &mut self.board;
        let undo = if let Some(buy) = &op.buy_card {
            let index = board.squads.len();
            board.squads.push(LiveBoardSquad {
                card_index: index as u32,
                unit_id: Some(buy.card_id),
                // Skill 4 raises subsequent purchases until the round ends.
                level: 1
                    + u32::from(self.elite_specialist)
                    + u32::from(
                        board
                            .build_skills
                            .iter()
                            .any(|pick| pick.round == round && pick.id == 4),
                    ),
                position: Some(buy.position),
                direction: 0,
                source: LiveSquadSource::Bought,
                round,
                equipment: Vec::new(),
                sold: false,
            });
            Undo::Buy(index)
        } else if let Some(moves) = &op.move_mech {
            Undo::Move(
                moves
                    .mech_list
                    .iter()
                    .filter_map(|mech| {
                        let index = mech.card_index as usize;
                        let squad = board.squads.get_mut(index)?;
                        let previous = (index, squad.position, squad.direction);
                        squad.position = Some(mech.position);
                        squad.direction = mech.direction;
                        Some(previous)
                    })
                    .collect(),
            )
        } else if let Some(upgrade) = &op.upgrade_card {
            let index = upgrade.card_index as usize;
            match board.squads.get_mut(index) {
                Some(squad) => {
                    squad.level += 1;
                    Undo::Upgrade(index)
                }
                None => Undo::Nothing,
            }
        } else if let Some(tech) = &op.upgrade_passive_skill {
            board
                .bought_techs
                .entry(tech.card_id)
                .or_default()
                .push(tech.skill_id);
            Undo::Tech(tech.card_id)
        } else if let Some(item) = &op.select_reinforce_item {
            if item.select_item_id != 0 {
                board.reinforcements.push(LiveRoundPick {
                    round,
                    id: item.select_item_id,
                });
            }
            let id = item.select_item_id.to_string();
            let skill = (Catalog::bundled().reinforcement_source(&id)
                == Some(ReinforcementSource::Spell))
            .then(|| add_skill(&mut self.skills, item.select_item_id))
            .flatten();
            let added = unit_drop(&id, round)
                .and_then(|(count, level, unit)| Some((count, level, unit.parse().ok()?)))
                .map_or(0, |(count, level, unit_id)| {
                    for _ in 0..count {
                        let card_index = board.squads.len() as u32;
                        board.squads.push(LiveBoardSquad {
                            card_index,
                            unit_id: Some(unit_id),
                            level: u32::from(level),
                            position: None,
                            direction: 0,
                            source: LiveSquadSource::Reinforcement,
                            round,
                            equipment: Vec::new(),
                            sold: false,
                        });
                    }
                    count as usize
                });
            // RollBack cannot undo a pick. Keep the step for round reconciliation only.
            self.round.push((
                Undo::Reinforcement {
                    squads: added,
                    picked: item.select_item_id != 0,
                    skill,
                },
                false,
            ));
            return;
        } else if let Some(equip) = &op.use_equipment {
            board.equipment.push(LiveEquipment {
                round,
                equipment_id: equip.equipment_id,
                card_index: equip.card_index,
            });
            let index = equip.card_index as usize;
            let squad = board.squads.get_mut(index);
            let target = squad.map(|squad| squad.equipment.push(equip.equipment_id));
            Undo::Equip(target.map(|()| index))
        } else if let Some(device) = &op.release_contraption {
            board.contraptions.push(LiveContraption {
                round,
                id: device.id,
                positions: device.positions.clone(),
            });
            Undo::Contraption
        } else if let Some(skill) = &op.release_commander_skill {
            let revealed = (!self.skills.contains_key(&skill.skill_index)).then(|| {
                self.skills.insert(skill.skill_index, None);
                skill.skill_index
            });
            let sold = (self.skills.get(&skill.skill_index) == Some(&Some(FIELD_RECOVERY)))
                .then(|| usize::try_from(skill.card_index).ok())
                .flatten()
                .filter(|&index| {
                    board
                        .squads
                        .get_mut(index)
                        .is_some_and(|squad| !std::mem::replace(&mut squad.sold, true))
                });
            board
                .commander_skills
                .entry(round)
                .or_default()
                .push(LiveCommanderSkill {
                    skill_index: skill.skill_index,
                    positions: skill.positions.clone(),
                    card_index: skill.card_index,
                    construction_index: skill.construction_index,
                });
            Undo::CommanderSkill {
                round,
                revealed,
                sold,
            }
        } else if let Some(unlock) = &op.unlock_unit {
            board.unlocked_units.push(unlock.card_id);
            Undo::Unlock
        } else if let Some(skill) = &op.active_build_skill {
            board.build_skills.push(LiveRoundPick {
                round,
                id: skill.skillid,
            });
            Undo::BuildSkill
        } else if let Some(research) = &op.active_research_center {
            board.research.push(LiveRoundPick {
                round,
                id: research.id,
            });
            Undo::Research(
                blueprint_skill(research.id).and_then(|skill| add_skill(&mut self.skills, skill)),
            )
        } else if let Some(tower) = &op.enhance_tower {
            board.tower_upgrades.push(LiveRoundPick {
                round,
                id: tower.tower_index,
            });
            Undo::Tower
        } else {
            Undo::Nothing
        };
        self.round.push((undo, true));
    }

    /// Insert placeholders so `index` exists, where this round began.
    fn reserve(&mut self, index: usize) {
        let len = self.board.squads.len();
        if index < len {
            return;
        }
        let count = index + 1 - len;
        let at = self.round_start.unwrap_or(len).min(len);
        let round = self.board.squads.get(at).map_or(1, |squad| squad.round);
        self.board.squads.splice(
            at..at,
            (0..count).map(|_| LiveBoardSquad {
                card_index: 0,
                unit_id: None,
                level: 1,
                position: None,
                direction: 0,
                source: LiveSquadSource::Extra,
                round,
                equipment: Vec::new(),
                sold: false,
            }),
        );
        self.renumber();
        for (undo, _) in &mut self.round {
            undo.shift(at, count);
        }
        self.round.push((Undo::Gap { at, count }, false));
    }

    fn renumber(&mut self) {
        for (index, squad) in self.board.squads.iter_mut().enumerate() {
            squad.card_index = index as u32;
        }
    }

    fn ensure_starters(&mut self) {
        if self.board.squads.is_empty() {
            self.board.squads = (0..STARTER_SQUADS)
                .map(|card_index| LiveBoardSquad {
                    card_index,
                    unit_id: None,
                    level: 1,
                    position: None,
                    direction: 0,
                    source: LiveSquadSource::Starter,
                    round: 1,
                    equipment: Vec::new(),
                    sold: false,
                })
                .collect();
        }
    }

    fn undo(&mut self, undo: Undo) {
        let board = &mut self.board;
        match undo {
            Undo::Buy(index) => {
                if index < board.squads.len() {
                    board.squads.remove(index);
                    self.renumber();
                    for (undo, _) in &mut self.round {
                        undo.close(index);
                    }
                }
            }
            Undo::Move(previous) => {
                for (index, position, direction) in previous.into_iter().rev() {
                    if let Some(squad) = board.squads.get_mut(index) {
                        squad.position = position;
                        squad.direction = direction;
                    }
                }
            }
            Undo::Upgrade(index) => {
                if let Some(squad) = board.squads.get_mut(index) {
                    squad.level = squad.level.saturating_sub(1).max(1);
                }
            }
            Undo::Tech(unit) => {
                if let Some(techs) = board.bought_techs.get_mut(&unit) {
                    techs.pop();
                    if techs.is_empty() {
                        board.bought_techs.remove(&unit);
                    }
                }
            }
            Undo::Unlock => {
                board.unlocked_units.pop();
            }
            Undo::Equip(target) => {
                board.equipment.pop();
                if let Some(squad) = target.and_then(|index| board.squads.get_mut(index)) {
                    squad.equipment.pop();
                }
            }
            Undo::Contraption => {
                board.contraptions.pop();
            }
            Undo::CommanderSkill {
                round,
                revealed,
                sold,
            } => {
                if let Some(skills) = board.commander_skills.get_mut(&round) {
                    skills.pop();
                    if skills.is_empty() {
                        board.commander_skills.remove(&round);
                    }
                }
                if let Some(squad) = sold.and_then(|index| board.squads.get_mut(index)) {
                    squad.sold = false;
                }
                if let Some(slot) = revealed {
                    self.skills.remove(&slot);
                }
            }
            Undo::BuildSkill => {
                board.build_skills.pop();
            }
            Undo::Research(slot) => {
                board.research.pop();
                if let Some(slot) = slot {
                    self.skills.remove(&slot);
                }
            }
            Undo::Tower => {
                board.tower_upgrades.pop();
            }
            Undo::Reinforcement {
                squads,
                picked,
                skill,
            } => {
                if let Some(slot) = skill {
                    self.skills.remove(&slot);
                }
                let keep = board.squads.len().saturating_sub(squads);
                board.squads.truncate(keep);
                if picked {
                    board.reinforcements.pop();
                }
            }
            Undo::Gap { at, count } => {
                let start = at.min(board.squads.len());
                let end = (at + count).min(board.squads.len());
                board.squads.drain(start..end);
                self.renumber();
                for _ in start..end {
                    for (undo, _) in &mut self.round {
                        undo.close(start);
                    }
                }
            }
            Undo::Nothing => {}
        }
    }
}

impl Undo {
    /// Follow squads that moved up after `count` placeholders were inserted at `at`.
    fn shift(&mut self, at: usize, count: usize) {
        let moved = |index: &mut usize| {
            if *index >= at {
                *index += count;
            }
        };
        match self {
            Self::Move(previous) => previous.iter_mut().for_each(|(index, ..)| moved(index)),
            Self::Upgrade(index) => moved(index),
            Self::Equip(Some(index)) => moved(index),
            Self::Gap { at: start, .. } => moved(start),
            Self::Buy(index) => moved(index),
            Self::CommanderSkill {
                sold: Some(index), ..
            } => moved(index),
            _ => {}
        }
    }

    /// Follow squads that moved down after the squad at `at` was removed.
    fn close(&mut self, at: usize) {
        let moved = |index: &mut usize| {
            if *index > at {
                *index -= 1;
            }
        };
        match self {
            Self::Move(previous) => previous.iter_mut().for_each(|(index, ..)| moved(index)),
            Self::Upgrade(index) => moved(index),
            Self::Equip(Some(index)) => moved(index),
            Self::Gap { at: start, .. } => moved(start),
            Self::Buy(index) => moved(index),
            Self::CommanderSkill {
                sold: Some(index), ..
            } => moved(index),
            _ => {}
        }
    }
}

/// Put `skill` in the first free slot unless the player has it already. Returns the slot.
fn add_skill(skills: &mut BTreeMap<u32, Option<u32>>, skill: u32) -> Option<u32> {
    if skills.values().any(|known| *known == Some(skill)) {
        return None;
    }
    let slot = (0..).find(|slot| !skills.contains_key(slot))?;
    skills.insert(slot, Some(skill));
    Some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(json: &str) -> BoardOps {
        serde_json::from_str(json).unwrap()
    }

    fn apply(tracker: &mut BoardTracker, round: u32, ops: &[&str]) {
        for json in ops {
            tracker.apply(&op(json), round);
        }
    }

    fn squad(tracker: &BoardTracker, index: usize) -> (Option<u32>, u32, Option<(i32, i32)>) {
        let squad = &tracker.board().squads[index];
        (
            squad.unit_id,
            squad.level,
            squad.position.map(|at| (at.x, at.y)),
        )
    }

    #[test]
    fn elite_recruitment_applies_only_to_later_purchases_this_round() {
        let mut tracker = BoardTracker::default();
        let buy = r#"{"BuyCard":{"cardId":32,"position":{"x":5}}}"#;
        let elite = r#"{"ActiveBuildSkill":{"skillid":4}}"#;
        let undo = r#"{"RollBack":{}}"#;
        apply(&mut tracker, 5, &[buy, undo, elite, buy]);
        assert_eq!(squad(&tracker, 5).1, 2);
        apply(&mut tracker, 5, &[undo, undo, buy, elite, buy]);
        assert_eq!(squad(&tracker, 5).1, 1);
        assert_eq!(squad(&tracker, 6).1, 2);
        tracker.start_round();
        apply(&mut tracker, 6, &[buy]);
        assert_eq!(squad(&tracker, 7).1, 1);
    }

    #[test]
    fn numbers_squads_after_the_starter_pack_and_tracks_moves_and_levels() {
        let mut tracker = BoardTracker::default();
        apply(
            &mut tracker,
            1,
            &[
                r#"{"MoveMech":{"mechList":[{"position":{"x":80,"y":-150}}]}}"#,
                r#"{"BuyCard":{"cardId":10,"position":{"x":35}}}"#,
                r#"{"MoveMech":{"mechList":[{"cardIndex":5,"position":{"x":140,"y":-205},"direction":1}]}}"#,
            ],
        );
        tracker.set_starter_units(&[2, 2, 2, 24, 24]);
        tracker.start_round();
        apply(
            &mut tracker,
            2,
            &[
                r#"{"SelectReinforceItem":{"selectItemID":1022315}}"#,
                r#"{"UpgradeCard":{"cardIndex":5}}"#,
                r#"{"UpgradePassiveSkill":{"cardID":10,"skillID":10210}}"#,
                r#"{"UseEquipment":{"equipmentID":131603,"cardIndex":6}}"#,
                r#"{"ReleaseContraption":{"id":20001,"positions":[{"y":12},{"x":3,"y":17}]}}"#,
                r#"{"UnlockUnit":{"cardId":9}}"#,
                r#"{"ActiveBuildSkill":{"skillid":3}}"#,
                r#"{"ActiveResearchCenter":{"id":4}}"#,
                r#"{"EnhanceTower":{}}"#,
            ],
        );
        let board = tracker.board();
        assert_eq!(squad(&tracker, 0), (Some(2), 1, Some((80, -150))));
        assert_eq!(squad(&tracker, 3), (Some(24), 1, None));
        assert_eq!(squad(&tracker, 5), (Some(10), 2, Some((140, -205))));
        assert_eq!(board.squads[5].direction, 1);
        // Unit drop 1022315: round 2, two squads of unit 15 at level 3.
        assert_eq!(squad(&tracker, 6), (Some(15), 3, None));
        assert_eq!(board.squads[7].source, LiveSquadSource::Reinforcement);
        assert_eq!(board.squads[6].equipment, [131603]);
        assert_eq!(board.bought_techs[&10], [10210]);
        assert_eq!(
            board.contraptions[0].positions[0],
            LivePosition { x: 0, y: 12 }
        );
        assert_eq!(board.unlocked_units, [9]);
        assert_eq!(board.build_skills[0].id, 3);
        assert_eq!(board.research[0].id, 4);
        assert_eq!(board.tower_upgrades[0].id, 0);
    }

    #[test]
    fn rollback_undoes_the_latest_change_but_not_a_reinforcement_pick() {
        let mut tracker = BoardTracker::default();
        let rollback = r#"{"RollBack":{}}"#;
        apply(
            &mut tracker,
            2,
            &[
                r#"{"SelectReinforceItem":{"selectItemID":1021228}}"#,
                r#"{"BuyCard":{"cardId":7,"position":{"x":5,"y":-150}}}"#,
                r#"{"MoveMech":{"mechList":[{"cardIndex":6,"position":{"x":-55,"y":-300}}]}}"#,
                r#"{"UpgradePassiveSkill":{"cardID":7,"skillID":10207}}"#,
                rollback,
                rollback,
            ],
        );
        assert_eq!(squad(&tracker, 6), (Some(7), 1, Some((5, -150))));
        assert!(tracker.board().bought_techs.is_empty());
        apply(&mut tracker, 2, &[rollback, rollback, rollback]);
        assert_eq!(tracker.board().squads.len(), 6);
        assert_eq!(tracker.board().reinforcements.len(), 1);

        // The authoritative round batch replaces everything this round, including the pick.
        tracker.replace_round(
            [&op(r#"{"BuyCard":{"cardId":9,"position":{"y":-140}}}"#)],
            2,
        );
        assert!(tracker.board().reinforcements.is_empty());
        assert_eq!(tracker.board().squads.len(), 6);
        assert_eq!(squad(&tracker, 5), (Some(9), 1, Some((0, -140))));
    }

    #[test]
    fn references_past_the_board_insert_squads_where_the_round_began() {
        let mut tracker = BoardTracker::default();
        apply(&mut tracker, 1, &[r#"{"BuyCard":{"cardId":10}}"#]);
        tracker.start_round();
        apply(
            &mut tracker,
            2,
            &[
                r#"{"BuyCard":{"cardId":28,"position":{"y":-160}}}"#,
                r#"{"UpgradeCard":{"cardIndex":5}}"#,
                // An officer unit joined at index 6, so the buy above is index 7.
                r#"{"MoveMech":{"mechList":[{"cardIndex":7,"position":{"x":40,"y":-170}}]}}"#,
            ],
        );
        let board = tracker.board();
        assert_eq!(board.squads.len(), 8);
        assert_eq!(board.squads[6].source, LiveSquadSource::Extra);
        assert_eq!(squad(&tracker, 7), (Some(28), 1, Some((40, -170))));
        assert_eq!(squad(&tracker, 5).1, 2);

        apply(&mut tracker, 2, &[r#"{"RollBack":{}}"#]);
        assert_eq!(squad(&tracker, 7), (Some(28), 1, Some((0, -160))));
        tracker.replace_round([], 2);
        assert_eq!(tracker.board().squads.len(), 6);
        assert_eq!(squad(&tracker, 5), (Some(10), 1, Some((0, 0))));
    }

    #[test]
    fn rollback_of_a_buy_after_a_unit_drop_removes_the_bought_squad() {
        let mut tracker = BoardTracker::default();
        apply(
            &mut tracker,
            2,
            &[
                r#"{"BuyCard":{"cardId":7,"position":{"x":5,"y":-150}}}"#,
                // Unit drop 1022315: round 2, two squads of unit 15 at level 3.
                r#"{"SelectReinforceItem":{"selectItemID":1022315}}"#,
                r#"{"RollBack":{}}"#,
            ],
        );
        let board = tracker.board();
        assert_eq!(board.squads.len(), 7);
        assert_eq!(squad(&tracker, 5), (Some(15), 3, None));
        assert_eq!(squad(&tracker, 6), (Some(15), 3, None));
        assert_eq!(board.squads[6].card_index, 6);
    }

    #[test]
    fn field_recovery_marks_the_squad_sold_and_rollback_restores_it() {
        let mut tracker = BoardTracker::default();
        // Slot 0 is a starting skill, the spell pick takes slot 1 and blueprint 2 grants
        // Field Recovery in slot 2, as in a build 2386 log.
        apply(
            &mut tracker,
            1,
            &[
                r#"{"BuyCard":{"cardId":10}}"#,
                r#"{"BuyCard":{"cardId":12}}"#,
                r#"{"ReleaseCommanderSkill":{"positions":[{"x":1}],"cardIndex":5,"constructionIndex":-1}}"#,
                r#"{"SelectReinforceItem":{"selectItemID":1200003}}"#,
                r#"{"ActiveResearchCenter":{"id":2}}"#,
                r#"{"ReleaseCommanderSkill":{"skillIndex":2,"positions":[{"x":1}],"cardIndex":5,"constructionIndex":-1}}"#,
            ],
        );
        let board = tracker.board();
        assert!(board.squads[5].sold);
        assert!(!board.squads[0].sold);
        assert_eq!(board.squads[6].card_index, 6);
        assert_eq!(board.known_squads().count(), 1);

        apply(&mut tracker, 1, &[r#"{"RollBack":{}}"#]);
        assert!(!tracker.board().squads[5].sold);
        assert_eq!(tracker.board().commander_skills[&1].len(), 1);
        // Undoing the blueprint frees slot 2, so a release there no longer sells.
        apply(
            &mut tracker,
            1,
            &[
                r#"{"RollBack":{}}"#,
                r#"{"ReleaseCommanderSkill":{"skillIndex":2,"cardIndex":5,"constructionIndex":-1}}"#,
            ],
        );
        assert!(!tracker.board().squads[5].sold);
    }
}
