//! Native single-seat deployment transitions for research and decision export.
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
