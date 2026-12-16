//! Native single-seat deployment transitions for research and decision export.
pub use mechcore_document::Position;
pub use mechcore_document::r#match::{
    Action, Offers, OpeningOffer, ReinforceChoice, SideState, SkillTarget, Turn,
};
use mechcore_document::{CompiledCatalog, transition};
use std::collections::BTreeMap;
use tb_actions::atomic::{DeploymentPlan, Step};

#[derive(Clone, Debug)]
pub struct Plan<'a> {
    pub state: SideState,
    pub ended: bool,
    red: bool,
    offers: Option<&'a Offers>,
    loadout: &'a BTreeMap<i32, Vec<i32>>,
}

impl<'a> Plan<'a> {
    pub fn new(
        mut state: SideState,
        red: bool,
        offers: Option<&'a Offers>,
        loadout: &'a BTreeMap<i32, Vec<i32>>,
    ) -> Self {
        transition::open_allowances(&mut state);
        if offers.is_some() && state.reinforce_choice.is_none() {
            state.reinforce_choice = Some(Offers::UNANSWERED);
        }
        Self {
            state,
            red,
            offers,
            loadout,
            ended: false,
        }
    }
}
impl DeploymentPlan for Plan<'_> {
    type Action = Action;
    fn after(&self, step: &Step<Action>) -> Result<Self, String> {
        if self.ended {
            return Err("deployment has ended".into());
        }
        let mut next = self.clone();
        let Step::Act(action) = step else {
            transition::check_reinforcement_finished(self.state.reinforce_choice, false)
                .map_err(|e| e.to_string())?;
            next.ended = true;
            return Ok(next);
        };
        if matches!(action, Action::ChooseAdvanceTeam { .. }) {
            return Err("opening choice outside round zero".into());
        }
        if let Action::UpgradeTechnology { unit, tech } = action
            && !self.loadout.get(unit).is_some_and(|ids| ids.contains(tech))
        {
            return Err("technology outside loadout".into());
        }
        transition::check_operation(&self.state, action).map_err(|e| e.to_string())?;
        next.state = transition::deployed(
            &CompiledCatalog::current().economy,
            &self.state,
            std::slice::from_ref(action),
            self.red,
            self.offers,
        )
        .map_err(|e| e.to_string())?;
        next.ended = matches!(action, Action::Concede);
        Ok(next)
    }
}

impl Plan<'_> {
    /// Generate one-step continuations for a batch of local grid points and
    /// spell paths. The caller can iterate spatial batches independently.
    pub fn choices(
        &self,
        round: u32,
        points: &[Position],
        areas: &[Vec<Position>],
    ) -> Vec<Step<Action>> {
        if self.ended {
            return vec![];
        }
        let mut choices = Vec::new();
        let mut consider = |action| {
            let step = Step::Act(action);
            if self.after(&step).is_ok() {
                choices.push(step);
            }
        };
        if let Some(deal) = self.offers
            && self.state.reinforce_choice == Some(Offers::UNANSWERED)
        {
            for index in 0..=deal.decline_index() {
                if let Some(id) = deal.choice(index) {
                    consider(Action::ChooseReinforceItem { index, id })
                }
            }
            return choices;
        }
        let catalog = CompiledCatalog::current();
        let positions = || {
            points
                .iter()
                .copied()
                .filter(|p| round >= 2 || p.x.unsigned_abs() <= 300)
        };
        for (&unit, techs) in self.loadout {
            if !self.state.unlocked_units.contains(&unit) {
                consider(Action::UnlockUnit { unit });
                continue;
            }
            for &tech in techs {
                consider(Action::UpgradeTechnology { unit, tech });
            }
            if self.state.shop.buys_remaining > 0 {
                for position in positions() {
                    for rotated in [false, true] {
                        consider(Action::BuyUnit {
                            unit,
                            position: Some(position),
                            rotated,
                        });
                    }
                }
            }
        }
        for u in self.state.active_units() {
            let index = u.index;
            if u.exp.is_some_and(mechcore_document::Experience::is_full) {
                consider(Action::UpgradeUnit { index });
            }
            for &equipment in &self.state.equipments {
                consider(Action::UseEquipment { equipment, index });
            }
            if u.movable(&self.state) {
                for position in positions() {
                    for rotated in [false, true] {
                        if u.position != Some(position) || u.rotated.unwrap_or(false) != rotated {
                            consider(Action::MoveUnit {
                                index,
                                position,
                                rotated,
                            });
                        }
                    }
                }
            }
        }
        for tower in 0..2 {
            consider(Action::StrengthenTower { tower });
        }
        for entry in &catalog.tower_cards.energy_tower_skills {
            consider(Action::ActiveEnergyTowerSkill { skill: entry.id });
        }
        for entry in &catalog.tower_cards.blueprints {
            consider(Action::ActiveBlueprint { id: entry.id });
        }
        for entry in catalog.contraptions.values() {
            for &position in points {
                consider(Action::ReleaseContraption {
                    contraption: entry.id,
                    position,
                });
            }
        }
        for slot in &self.state.battle_skills {
            if slot.cooldown > 0 || slot.release.is_some() {
                continue;
            }
            let mut release = |target| {
                consider(Action::ReleaseCommanderSkill {
                    index: slot.index,
                    id: slot.id,
                    target,
                })
            };
            if catalog.is_recovery_skill(slot.id)
                || catalog.is_training_skill(slot.id)
                || catalog.is_redeploy_skill(slot.id)
            {
                for u in self.state.active_units() {
                    release(SkillTarget::Unit(u.index));
                }
                if catalog.is_recovery_skill(slot.id) {
                    for c in &self.state.constructions {
                        release(SkillTarget::Construction(c.index));
                    }
                }
            } else {
                for area in areas {
                    release(SkillTarget::Area(area.clone()));
                }
            }
        }
        if self.after(&Step::EndTurn).is_ok() {
            choices.push(Step::EndTurn);
        }
        choices
    }
}

/// Metadata recorded for a seat, including account name, rating and stream seed.
/// The local replay and `Player.log` carry these fields; offline analysis may retain them.
#[derive(Debug)]
pub struct Seat {
    pub name: Option<String>,
    pub elo_score: Option<i32>,
    pub seed: Option<i32>,
    pub offers: Vec<OpeningOffer>,
    pub chosen: Option<i32>,
    pub loadout: BTreeMap<i32, Vec<i32>>,
}

#[derive(Debug)]
pub struct Decisions {
    pub seats: [Seat; 2],
    pub turns: Vec<Turn>,
}

pub fn historical(bytes: &[u8]) -> Result<Decisions, String> {
    let game = mechcore_document::upgrade::upgrade_match_stated_all_rounds(bytes)?;
    Ok(Decisions {
        seats: [game.blue, game.red].map(|s| Seat {
            name: s.name,
            elo_score: s.elo_score,
            seed: s.seed,
            offers: s.offers,
            chosen: s.opening.map(|o| o.choose),
            loadout: s.tech_loadout,
        }),
        turns: game.turns,
    })
}

pub fn recorded(bytes: &[u8]) -> Result<Decisions, String> {
    let convert = mechcore_document::convert::match_from_grbr;
    let game = convert(bytes).or_else(|error| {
        let (prefix, _) = tb_grbr::envelope::before_incomplete_turn(bytes).ok_or(error)?;
        convert(prefix.as_bytes())
    })?;
    Ok(Decisions {
        seats: [game.blue, game.red].map(|s| Seat {
            name: Some(s.name),
            elo_score: s.elo_score,
            seed: s.seed,
            offers: s.opening.offers,
            chosen: s.opening.choose,
            loadout: s.tech_loadout,
        }),
        turns: game.turns,
    })
}

pub fn offer(id: i32) -> (bool, Option<i32>) {
    let economy = &CompiledCatalog::current().economy;
    (economy.unit_reinforcement(id).is_some(), economy.card(id))
}

/// Replay the complete command stream independently of the atomic exporter.
pub fn reference(turn: &Turn, red: bool) -> Result<SideState, String> {
    let (state, actions) = if red {
        (&turn.state.red, &turn.actions.red)
    } else {
        (&turn.state.blue, &turn.actions.blue)
    };
    let mut state = state.clone();
    transition::open_allowances(&mut state);
    if turn.state.reinforce_offers.is_some() && state.reinforce_choice.is_none() {
        state.reinforce_choice = Some(Offers::UNANSWERED);
    }
    transition::deployed(
        &CompiledCatalog::current().economy,
        &state,
        actions,
        red,
        turn.state.reinforce_offers.as_ref(),
    )
    .map_err(|e| e.to_string())
}

/// Prefer the final pose at purchase time. Retain the original sequence
/// whenever an intermediate cell or a crossing changes the native afterstate.
pub fn canonical(
    plan: &Plan,
    actions: &[Action],
    expected: &SideState,
) -> Result<Vec<Action>, String> {
    let mut trace = plan.clone();
    let mut buys = BTreeMap::new();
    let mut output = Vec::new();
    for action in actions {
        if let Action::BuyUnit { .. } = action {
            buys.insert(trace.state.next_index.unit, output.len());
        }
        trace = trace.after(&Step::Act(action.clone()))?;
        if let Action::MoveUnit {
            index,
            position,
            rotated,
        } = action
            && let Some(&slot) = buys.get(index)
            && let Action::BuyUnit {
                position: at,
                rotated: turn,
                ..
            } = &mut output[slot]
        {
            *at = Some(*position);
            *turn = *rotated;
        } else {
            output.push(action.clone())
        }
    }
    if trace.state != *expected {
        return Err("original deployment mismatch".into());
    }
    if output.len() < actions.len()
        && output
            .iter()
            .try_fold(plan.clone(), |p, a| p.after(&Step::Act(a.clone())))
            .is_ok_and(|p| p.state == *expected)
    {
        Ok(output)
    } else {
        Ok(actions.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ending_is_terminal_and_does_not_spend() {
        let loadout = BTreeMap::new();
        let p = Plan::new(SideState::default(), false, None, &loadout);
        let saved = p.after(&Step::EndTurn).unwrap();
        assert_eq!(saved.state, p.state);
        assert!(saved.after(&Step::EndTurn).is_err());
        let offers = Offers {
            dealt: vec![],
            refund: 50,
        };
        let pending = Plan::new(p.state, true, Some(&offers), &loadout);
        assert!(pending.after(&Step::EndTurn).is_err());
        let choices = pending.choices(2, &[], &[]);
        assert_eq!(choices.len(), 1);
        let picked = pending.after(&choices[0]).unwrap();
        assert_eq!(picked.state.supply, 50);
        assert!(picked.choices(2, &[], &[]).contains(&Step::EndTurn));
        assert!(saved.choices(2, &[], &[]).is_empty());
        assert_eq!(
            pending
                .legal([Step::Act(Action::ChooseReinforceItem {
                    index: 0,
                    id: ReinforceChoice::Refund(50)
                })])
                .count(),
            1
        );
    }
}
