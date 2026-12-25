//! Counter recommendations for the replay drawer.

use tb_analysis::live_calc::{CounterContext, CounterRanking, rank_counters};
use tb_analysis::{CounterAction, TechCounterReport, TechThreatTag, analyze_matchup_tech};
use tb_domain::{MatchMode, MatchSnapshot, PatchData, RoundSnapshot, Text, text};

use super::loadout::{HangarLoadout, is_tech_allowed};
use super::players::opposing_players;

/// Counter recommendations and warnings for the replay drawer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TacticsVM {
    pub opponent_name: String,
    pub threats: Vec<ThreatChipVM>,
    pub counters: Vec<CounterCardVM>,
    pub pivot_risks: Vec<Text>,
    pub suppressed_notes: Vec<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ThreatChipVM {
    pub label: &'static str,
    pub summary: &'static str,
    pub severity: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CounterCardVM {
    pub unit_id: String,
    pub unit_name: String,
    pub suggested_tech: Option<String>,
    pub action: CounterAction,
    pub reason: Text,
}

/// Build the 3-stage deduplicated `TacticsVM` for one round.
/// `inspect_own_weaknesses == false` (default) counters the opponent; `true` inspects own weaknesses.
pub(crate) fn build_tactics_vm(
    snapshot: &MatchSnapshot,
    round: &RoundSnapshot,
    own_player_idx: usize,
    inspect_own_weaknesses: bool,
    loadout: &HangarLoadout,
    display_name: impl Fn(&str) -> String,
) -> Option<TacticsVM> {
    let two_player = snapshot.meta.players.len() == 2 || snapshot.meta.mode == MatchMode::OneVsOne;
    if !two_player || round.players.len() < 2 || snapshot.meta.players.len() < 2 {
        return None;
    }
    let own = snapshot.meta.players.get(own_player_idx)?;
    let opp = opposing_players(snapshot, own_player_idx)
        .into_iter()
        .next()
        .or_else(|| snapshot.meta.players.iter().find(|p| p.id != own.id))?;

    let (defender, attacker) = if inspect_own_weaknesses {
        (opp, own)
    } else {
        (own, opp)
    };

    let defender_state = round.players.get(&defender.id)?;
    let attacker_state = round.players.get(&attacker.id)?;
    let patch = PatchData::bundled();
    let mut report = analyze_matchup_tech(defender_state, attacker_state, patch);
    if !inspect_own_weaknesses {
        // Only recommend techs the player actually brings into the match.
        report.recommendations.retain(|rec| {
            rec.suggested_tech
                .as_deref()
                .is_none_or(|tech| is_tech_allowed(loadout, &rec.unit_id, tech, patch))
        });
    }

    let suppressed: Vec<String> = report
        .suppressed_units
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    let context = CounterContext {
        own: Some(defender_state),
        round: Some(round.round_number),
        remaining_supply: None,
        unlocked_units: &[],
    };
    let ranking = rank_counters(attacker_state, &suppressed, None, &context, patch);
    Some(from_counter_report(
        &display_name(&attacker.name),
        report,
        ranking,
    ))
}

/// Most counter cards in the replay drawer.
const MAX_COUNTER_CARDS: usize = 4;

fn from_counter_report(
    opponent_name: &str,
    report: TechCounterReport,
    ranking: CounterRanking,
) -> TacticsVM {
    let threats = report
        .threats
        .into_iter()
        .map(|tag| ThreatChipVM {
            label: tag.label(),
            summary: tag.summary(),
            severity: match tag {
                TechThreatTag::HiddenAntiAir | TechThreatTag::DebuffHeavy => "ember",
                TechThreatTag::AntiChaffSplash | TechThreatTag::ArmorOrRegen => "oxide",
                _ => "info",
            },
        })
        .collect();

    // Deduplicate pivot warnings into Section 3 instead of repeating on every card.
    let mut pivot_risks = Vec::new();
    let mut counters = Vec::new();

    for rec in report.recommendations {
        if let Some(warning) = rec.pivot_warning
            && !pivot_risks.contains(&warning)
        {
            pivot_risks.push(warning);
        }
        if counters.len() < MAX_COUNTER_CARDS {
            counters.push(CounterCardVM {
                unit_id: rec.unit_id,
                unit_name: rec.unit_name,
                suggested_tech: rec.suggested_tech,
                action: rec.action,
                reason: rec.reason,
            });
        }
    }

    // Fill the remaining cards with the level- and tech-aware ranking shared with Live.
    for counter in ranking.counters {
        if counters.len() >= MAX_COUNTER_CARDS {
            break;
        }
        let unit_id = counter.unit_id.to_string();
        if counters.iter().any(|card| card.unit_id == unit_id) {
            continue;
        }
        counters.push(CounterCardVM {
            unit_id,
            unit_name: counter.unit_name,
            suggested_tech: None,
            action: CounterAction::Buy,
            reason: text!("Best into {}: {}", counter.target_name, counter.reason),
        });
    }
    for tech in ranking.enemy_techs.into_iter().filter(|tech| tech.bought) {
        let note = tech.note();
        if !pivot_risks.contains(&note) {
            pivot_risks.push(note);
        }
    }

    let suppressed_notes = report
        .suppressed_units
        .into_iter()
        .map(|(_, note)| note)
        .collect();

    TacticsVM {
        opponent_name: opponent_name.to_owned(),
        threats,
        counters,
        pivot_risks,
        suppressed_notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tactics_vm_deduplicates_pivot_risks_and_caps_counters() {
        let report = TechCounterReport {
            threats: vec![TechThreatTag::HiddenAntiAir],
            suppressed_units: vec![],
            recommendations: (0..6)
                .map(|i| tb_analysis::CounterRecommendation {
                    unit_id: "16".to_owned(),
                    unit_name: format!("Unit {i}"),
                    suggested_tech: None,
                    action: CounterAction::Buy,
                    tags: vec![TechThreatTag::HiddenAntiAir],
                    reason: Text::new("One line.", vec![]),
                    pivot_warning: Some(Text::new("Same AA warning", vec![])),
                    threat_units: vec![],
                })
                .collect(),
        };
        let vm = from_counter_report("Enemy", report, CounterRanking::default());
        assert_eq!(vm.counters.len(), 4);
        assert_eq!(vm.pivot_risks, vec![Text::new("Same AA warning", vec![])]);
    }

    #[test]
    fn tactics_vm_fills_cards_from_the_shared_ranking() {
        let report = TechCounterReport {
            threats: vec![],
            suppressed_units: vec![],
            recommendations: vec![],
        };
        let ranking = CounterRanking {
            counters: vec![tb_analysis::live_calc::LiveCounter {
                unit_id: 4,
                unit_name: "Melting Point".to_owned(),
                fit: 5.0,
                eff_pct: 100.0,
                val_per_100: 25.0,
                score: 100.0,
                over_budget: false,
                placement: None,
                timing: None,
                target_name: "Fortress".to_owned(),
                reason: Text::new("Ramping beam melts Giants", vec![]),
                answers: vec![],
                punishers: vec![],
                gap_discount_pts: 0.0,
                avoid_penalty_pts: 0.0,
                style_bonus: false,
                chaff_saturated: false,
                unit_cost: 400.0,
                unlock_cost: 0.0,
            }],
            avoid: vec![],
            enemy_techs: vec![tb_analysis::live_calc::EnemyCounterTech {
                unit_name: "Mustang".to_owned(),
                tech_name: "Aerial Specialization".to_owned(),
                equipped: true,
                bought: true,
            }],
        };
        let vm = from_counter_report("Enemy", report, ranking);
        assert_eq!(
            vm.counters[0].reason.to_string(),
            "Best into Fortress: Ramping beam melts Giants"
        );
        assert_eq!(
            vm.pivot_risks
                .iter()
                .map(Text::to_string)
                .collect::<Vec<_>>(),
            ["Enemy Mustang bought Aerial Specialization"]
        );
    }

    #[test]
    fn one_v_one_tactics_ignore_stale_equal_team_values() {
        let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot =
            tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled())).unwrap();
        for player in &mut snapshot.meta.players {
            player.team = Some("0".to_owned());
        }
        assert_eq!(opposing_players(&snapshot, 0).len(), 1);
        let tactics = build_tactics_vm(
            &snapshot,
            &snapshot.rounds[0],
            0,
            false,
            &HangarLoadout::new(),
            |name| name.to_owned(),
        );
        assert!(tactics.is_some());
    }
}
