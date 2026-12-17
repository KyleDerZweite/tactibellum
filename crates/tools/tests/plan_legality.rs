//! Regression check that recorded replay decisions pass `Plan::choices` and `Plan::after`.
use std::collections::BTreeMap;
use tb_actions::atomic::{DeploymentPlan, Step};
use tb_combat::planning::{self, Action, Plan, Position, SkillTarget};

#[test]
fn fixture_actions_are_legal_and_apply_cleanly() {
    let bytes = include_bytes!("../../../fixtures/replays/ranked-2379.grbr");
    let xml = tb_grbr::envelope::xml_text(bytes).unwrap().replacen(
        "<Version>2379</Version>",
        "<Version>2386</Version>",
        1,
    );
    let game = planning::recorded(xml.as_bytes()).expect("fixture replay");
    let mut checked = 0usize;
    let mut special_moves = 0usize;
    for turn in &game.turns {
        let round = u32::try_from(turn.round).unwrap();
        let offers = turn.state.reinforce_offers.as_ref();
        for (side, seat) in game.seats.iter().enumerate() {
            let (state, actions) = if side == 0 {
                (&turn.state.blue, &turn.actions.blue)
            } else {
                (&turn.state.red, &turn.actions.red)
            };
            let mut plan = Plan::new(state.clone(), side == 1, offers, &seat.loadout);
            let mut move_counts: BTreeMap<i32, usize> = BTreeMap::new();
            let origins: BTreeMap<i32, Position> = state
                .active_units()
                .filter_map(|unit| unit.position.map(|position| (unit.index, position)))
                .collect();
            for action in actions {
                if let Action::MoveUnit { index, .. } = action {
                    *move_counts.entry(*index).or_default() += 1;
                }
            }
            for action in actions {
                let step = Step::Act(action.clone());
                let (points, areas) = match action {
                    Action::BuyUnit {
                        position: Some(position),
                        ..
                    } => (vec![*position], Vec::new()),
                    Action::MoveUnit { position, .. } => (vec![*position], Vec::new()),
                    Action::ReleaseContraption { position, .. } => (vec![*position], Vec::new()),
                    Action::ReleaseCommanderSkill {
                        target: SkillTarget::Area(area),
                        ..
                    } => (Vec::new(), vec![area.clone()]),
                    _ => (Vec::new(), Vec::new()),
                };
                let choices = plan.choices(round, &points, &areas);
                let default_landing = matches!(action, Action::BuyUnit { position: None, .. });
                let special = match action {
                    Action::MoveUnit {
                        index, position, ..
                    } => {
                        let batch = move_counts.iter().any(|(&other, &count)| {
                            other != *index && count > 0 && origins.get(&other) == Some(position)
                        });
                        batch || move_counts.get(index).copied().unwrap_or(0) > 1
                    }
                    _ => false,
                };
                if !default_landing && !special && !matches!(action, Action::Concede) {
                    assert!(
                        choices.contains(&step),
                        "missing from choices: round {} side {side} {action:?}",
                        turn.round
                    );
                }
                if special && !choices.contains(&step) {
                    special_moves += 1;
                }
                plan = plan.after(&step).unwrap_or_else(|error| {
                    panic!("round {} side {side} {action:?}: {error}", turn.round)
                });
                checked += 1;
            }
        }
    }
    assert!(checked > 0);
    eprintln!("checked {checked} actions, {special_moves} special moves");
}
