//! Round timeline entries and per-round activity.

use std::collections::{BTreeMap, BTreeSet};

use tb_domain::{ActionKind, Catalog, CatalogKind, FightResult, MatchSnapshot};

use crate::tr;

use super::match_summary::MatchOutcome;

/// Formatted round pill for the Round Timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoundVM {
    pub index: usize,
    pub round_number: u32,
    pub outcome: MatchOutcome,
    /// Concise delta label, e.g. `W · +340 DMG`, `L · -276 HP`, `W · 0 DMG taken`.
    pub delta_label: String,
    pub is_turning_point: bool,
    pub aria_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlayerActivityVM {
    pub heading: String,
    pub entries: Vec<RoundChangeVM>,
}

pub(crate) type UnitKindKey = (String, String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoundChangeVM {
    pub kind: &'static str,
    pub badge: &'static str,
    pub label: String,
    pub unit_key: Option<UnitKindKey>,
}

/// Summarize recorded deployment activity for each player in the selected round.
pub(crate) fn build_round_changes(
    snapshot: &MatchSnapshot,
    round_index: usize,
    own_player_idx: usize,
    display_name: impl Fn(&str) -> String,
) -> Vec<PlayerActivityVM> {
    let Some(round) = snapshot.rounds.get(round_index) else {
        return Vec::new();
    };
    let catalog = Catalog::bundled();
    let unit_name = |id: &str| catalog.lookup(CatalogKind::Unit, id, None).name;
    let players = &snapshot.meta.players;
    let mut groups = Vec::new();

    for (index, player) in players.iter().enumerate() {
        let heading = if index == own_player_idx {
            tr!("You").to_owned()
        } else if players.len() == 2 {
            tr!("Opponent").to_owned()
        } else {
            display_name(&player.name)
        };

        let mut entries = Vec::new();
        if let Some(state) = round.players.get(&player.id) {
            let actions = || state.actions.iter().filter(|action| !action.undone);
            let bought: BTreeSet<_> = actions()
                .filter(|action| action.kind == ActionKind::Buy)
                .filter_map(|action| action.instance_id.as_deref())
                .collect();
            let mut upgrades = BTreeMap::<_, u8>::new();
            for id in actions()
                .filter(|action| action.kind == ActionKind::Upgrade)
                .filter_map(|action| action.instance_id.as_deref())
            {
                let count = upgrades.entry(id).or_default();
                *count = count.saturating_add(1);
            }

            let mut buys = BTreeMap::new();
            let mut upgraded = BTreeMap::new();
            let mut sold = BTreeMap::new();
            for unit in state.units.iter().chain(&state.removed_units) {
                let unit_id = unit.unit_id.as_str();
                let id = unit.instance_id.as_str();
                let upgrade_count = upgrades.get(id).copied().unwrap_or_default();
                if bought.contains(id) {
                    let level = unit.level.saturating_sub(upgrade_count).max(1);
                    *buys.entry((unit_id, level)).or_insert(0) += 1;
                }
                if upgrade_count > 0 {
                    *upgraded.entry((unit_id, unit.level)).or_insert(0) += 1;
                }
            }
            for unit in &state.removed_units {
                *sold.entry((unit.unit_id.as_str(), unit.level)).or_insert(0) += 1;
            }
            for (kind, badge, counts) in [
                (tr!("Buy"), "+", buys),
                (tr!("Upgrade"), "↑", upgraded),
                (tr!("Sell"), "−", sold),
            ] {
                entries.extend(counts.into_iter().map(|((id, level), count)| {
                    let name = unit_name(id);
                    let label = if count > 1 {
                        tr!("{}× {} L{}", count, name, level)
                    } else {
                        tr!("{} L{}", name, level)
                    };
                    RoundChangeVM {
                        kind,
                        badge,
                        label,
                        unit_key: Some((player.id.clone(), id.to_owned())),
                    }
                }));
            }

            let mut techs = BTreeSet::new();
            for action in actions() {
                let Some(reference) = &action.reference else {
                    continue;
                };
                match (action.kind, action.unit_id.as_deref()) {
                    (ActionKind::Tech, Some(id)) if techs.insert((id, &reference.id)) => {
                        entries.push(RoundChangeVM {
                            kind: tr!("Tech unlock"),
                            badge: "⚡",
                            label: format!("{} · {}", unit_name(id), reference.name),
                            unit_key: Some((player.id.clone(), id.to_owned())),
                        });
                    }
                    (ActionKind::Reinforcement, _) if reference.id != "0" => {
                        entries.push(RoundChangeVM {
                            kind: tr!("Reinforcement"),
                            badge: tr!("Drop"),
                            label: reference.name.clone(),
                            unit_key: action
                                .unit_id
                                .as_ref()
                                .map(|id| (player.id.clone(), id.clone())),
                        });
                    }
                    (ActionKind::Specialist, _) => entries.push(RoundChangeVM {
                        kind: tr!("Specialist"),
                        badge: tr!("Specialist"),
                        label: reference.name.clone(),
                        unit_key: None,
                    }),
                    _ => {}
                }
            }
            entries.extend(state.active_spells.iter().map(|spell| RoundChangeVM {
                kind: tr!("Active spell"),
                badge: tr!("Spell"),
                label: spell.name.clone(),
                unit_key: None,
            }));
        }
        groups.push(PlayerActivityVM { heading, entries });
    }
    if own_player_idx < groups.len() {
        groups[..=own_player_idx].rotate_right(1);
    }
    groups
}

/// Build clean `RoundVM` entries for the Round Timeline, eliminating `Win +0 HP`
/// and ensuring the final round always carries a consistent outcome badge.
pub(crate) fn build_round_vms(snapshot: &MatchSnapshot, own_player_idx: usize) -> Vec<RoundVM> {
    let own_id = snapshot
        .meta
        .players
        .get(own_player_idx)
        .map(|p| p.id.as_str());
    let total = snapshot.rounds.len();
    let turning_point = (total >= 3)
        .then(|| {
            snapshot
                .rounds
                .iter()
                .rev()
                .filter_map(|round| {
                    let outcome = round.outcome.as_ref()?.player(own_id?)?;
                    let damage = outcome.damage_dealt.unwrap_or_default().unsigned_abs();
                    let hp_loss = outcome
                        .reactor_hp_after
                        .zip(outcome.reactor_hp_before)
                        .map_or(0, |(after, before)| after.abs_diff(before));
                    let swing = damage.max(hp_loss);
                    (swing > 0).then_some((round.round_number, swing))
                })
                .max_by_key(|&(_, swing)| swing)
                .map(|(round, _)| round)
        })
        .flatten();

    snapshot
        .rounds
        .iter()
        .enumerate()
        .map(|(index, round)| {
            let is_last = index + 1 == total;
            let player_outcome = own_id.and_then(|id| round.outcome.as_ref()?.player(id));

            let mut outcome = match player_outcome.and_then(|o| o.result) {
                Some(FightResult::Win) => MatchOutcome::Win,
                Some(FightResult::Lose) => MatchOutcome::Loss,
                Some(FightResult::Draw) => MatchOutcome::Draw,
                None => MatchOutcome::Unknown,
            };

            // Final round fallback: if fight result was omitted (e.g. lethal or concede),
            // infer from MatchResult so the last round always has a consistent badge.
            if outcome == MatchOutcome::Unknown
                && is_last
                && let Some(id) = own_id
            {
                if snapshot
                    .meta
                    .result
                    .winner_player_ids
                    .iter()
                    .any(|w| w == id)
                {
                    outcome = MatchOutcome::Win;
                } else if !snapshot.meta.result.winner_player_ids.is_empty() {
                    outcome = MatchOutcome::Loss;
                }
            }

            let damage_dealt = player_outcome.and_then(|o| o.damage_dealt).unwrap_or(0);
            let hp_delta =
                player_outcome.and_then(|o| Some(o.reactor_hp_after? - o.reactor_hp_before?));

            let delta_label = match outcome {
                MatchOutcome::Win => {
                    if damage_dealt > 0 {
                        tr!("W · +{} DMG", damage_dealt)
                    } else {
                        tr!("W · 0 DMG taken").to_owned()
                    }
                }
                MatchOutcome::Loss => {
                    if let Some(delta) = hp_delta
                        && delta < 0
                    {
                        tr!("L · {} HP", delta)
                    } else if is_last && snapshot.meta.result.conceded_by.as_deref() == own_id {
                        tr!("L · Conceded").to_owned()
                    } else {
                        tr!("L").to_owned()
                    }
                }
                MatchOutcome::Draw => tr!("D · Draw").to_owned(),
                MatchOutcome::Unknown => tr!("R{}", round.round_number),
            };

            let is_turning_point = turning_point == Some(round.round_number);
            let aria_label = if is_turning_point {
                tr!(
                    "Round {}: {}, Key turning point",
                    round.round_number,
                    &delta_label
                )
            } else {
                tr!("Round {}: {}", round.round_number, &delta_label)
            };

            RoundVM {
                index,
                round_number: round.round_number,
                outcome,
                delta_label,
                is_turning_point,
                aria_label,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use tb_domain::PatchData;

    #[test]
    fn round_vm_never_emits_win_plus_zero_hp() {
        let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
        let snapshot =
            tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled())).unwrap();
        let rounds = build_round_vms(&snapshot, 0);
        assert!(!rounds.is_empty());
        for r in &rounds {
            assert!(
                !r.delta_label.contains("+0 HP"),
                "forbidden +0 HP in {}",
                r.delta_label
            );
            assert!(
                !r.delta_label.to_lowercase().contains("reactor"),
                "forbidden reactor label in {}",
                r.delta_label
            );
        }
        // Final round must carry a resolved Win/Loss badge.
        let last = rounds.last().unwrap();
        assert!(matches!(
            last.outcome,
            MatchOutcome::Win | MatchOutcome::Loss
        ));
    }
}
