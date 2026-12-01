//! Player rounds with their adjacent states and accumulated research.

use std::collections::BTreeMap;

use tb_domain::{MatchSnapshot, PatchData, PlayerRoundState, RoundSnapshot};

use crate::metrics::{
    Composition, Research, ResearchCosts, composition, economy, record_research, research_costs,
};
use crate::report::EconomyMetrics;

pub const RULE_SUPPORT_NOTE: &str = "Rule findings are available for two-player 1v1 replays.";

/// Deployment rounds in ascending order.
pub fn analysis_rounds(snapshot: &MatchSnapshot) -> Vec<&RoundSnapshot> {
    let mut rounds: Vec<_> = snapshot
        .rounds
        .iter()
        .filter(|r| r.round_number > 0)
        .collect();
    rounds.sort_by_key(|r| r.round_number);
    rounds
}

pub fn supports_rules(snapshot: &MatchSnapshot) -> bool {
    snapshot.is_one_vs_one()
}

/// One player's round with everything the metrics and rules need.
#[derive(Debug)]
pub struct PlayerRound<'a> {
    pub round_number: u32,
    pub player_id: &'a str,
    pub state: &'a PlayerRoundState,
    pub opponent: Option<&'a PlayerRoundState>,
    pub composition: Composition,
    pub economy: EconomyMetrics,
    pub tech: ResearchCosts,
}

/// Every player round in round order, then player ID order.
pub fn player_rounds<'a>(snapshot: &'a MatchSnapshot, patch: &PatchData) -> Vec<PlayerRound<'a>> {
    let rounds = analysis_rounds(snapshot);
    let by_number: BTreeMap<u32, &RoundSnapshot> =
        rounds.iter().map(|r| (r.round_number, *r)).collect();
    let mut research: BTreeMap<&str, Research> = BTreeMap::new();
    let mut incomplete: BTreeMap<&str, bool> = BTreeMap::new();
    let mut out = Vec::new();
    for round in rounds {
        for (player_id, state) in &round.players {
            let player_id = player_id.as_str();
            let opponent = snapshot
                .meta
                .players
                .iter()
                .find(|p| p.id != player_id)
                .and_then(|p| round.players.get(&p.id));
            let adjacent = |n: Option<u32>| {
                n.and_then(|n| by_number.get(&n))
                    .and_then(|r| r.players.get(player_id))
            };
            let previous = adjacent(round.round_number.checked_sub(1));
            let next = adjacent(round.round_number.checked_add(1));
            let researched = research.entry(player_id).or_default();
            if !record_research(researched, state) {
                incomplete.insert(player_id, true);
            }
            let mut tech = research_costs(researched, patch);
            tech.complete &= !incomplete.contains_key(player_id);
            out.push(PlayerRound {
                round_number: round.round_number,
                player_id,
                state,
                opponent,
                composition: composition(state, patch),
                economy: economy(state, previous, next, tech.total),
                tech,
            });
        }
    }
    out
}
