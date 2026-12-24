//! Who is who in a match: local player detection, opponents and matchup titles.

use std::collections::BTreeMap;

use tb_domain::{MatchMode, MatchSnapshot, PlayerMeta};

/// Infer the local player's name by finding the most frequent player across matches.
/// Returns `None` if fewer than 2 matches are available or there is a tie.
pub fn infer_local_player_name<'a>(
    pairs: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Option<String> {
    let mut counts: BTreeMap<String, (String, usize)> = BTreeMap::new();
    let mut total_matches = 0usize;
    for (p1, p2) in pairs {
        total_matches += 1;
        for name in [p1, p2] {
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed == "Commander" || trimmed == "Opponent" {
                continue;
            }
            let key = trimmed.to_lowercase();
            counts
                .entry(key)
                .and_modify(|(_, c)| *c += 1)
                .or_insert_with(|| (trimmed.to_owned(), 1));
        }
    }
    if total_matches < 2 {
        return None;
    }
    let mut ranked: Vec<(String, usize)> = counts.into_values().collect();
    ranked.sort_by_key(|a| std::cmp::Reverse(a.1));
    let (top_name, top_count) = ranked.first()?;
    if *top_count < 2 {
        return None;
    }
    if ranked.get(1).is_some_and(|(_, c)| *c == *top_count) {
        return None;
    }
    Some(top_name.clone())
}

/// Resolve which player index is the user's own side (prefers configured name, else player 0).
pub fn resolve_own_player_index(snapshot: &MatchSnapshot, preferred_name: &str) -> usize {
    find_own_player_index(snapshot, preferred_name).unwrap_or(0)
}

/// Index of the preferred player, or `None` when a known name is absent (a spectated match).
/// An empty name keeps the first player so single replays still show a perspective.
pub(super) fn find_own_player_index(
    snapshot: &MatchSnapshot,
    preferred_name: &str,
) -> Option<usize> {
    let needle = preferred_name.trim().to_lowercase();
    if needle.is_empty() {
        return Some(0);
    }
    snapshot
        .meta
        .players
        .iter()
        .position(|p| p.name.to_lowercase() == needle)
}

pub(crate) fn normalized_team(player: &PlayerMeta) -> Option<&str> {
    player
        .team
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// Return opposing players for `own_player_idx`, never including confirmed allies.
///
/// In 2v2, only players with a confirmed opposing team are returned; when team
/// metadata is missing or incomplete, no player is guessed as an opponent.
/// In FFA, every other player is an opponent.
pub fn opposing_players(snapshot: &MatchSnapshot, own_player_idx: usize) -> Vec<&PlayerMeta> {
    let Some(own) = snapshot.meta.players.get(own_player_idx) else {
        return Vec::new();
    };
    let own_team = normalized_team(own);

    match snapshot.meta.mode {
        MatchMode::TwoVsTwo => {
            let Some(own_team) = own_team else {
                return Vec::new();
            };
            snapshot
                .meta
                .players
                .iter()
                .enumerate()
                .filter(|(idx, player)| {
                    *idx != own_player_idx
                        && normalized_team(player).is_some_and(|team| team != own_team)
                })
                .map(|(_, player)| player)
                .collect()
        }
        MatchMode::Ffa => snapshot
            .meta
            .players
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != own_player_idx)
            .map(|(_, player)| player)
            .collect(),
        MatchMode::OneVsOne => snapshot
            .meta
            .players
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != own_player_idx)
            .map(|(_, player)| player)
            .collect(),
        MatchMode::Unknown if snapshot.meta.players.len() == 2 => snapshot
            .meta
            .players
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx != own_player_idx)
            .map(|(_, player)| player)
            .collect(),
        MatchMode::Unknown => snapshot
            .meta
            .players
            .iter()
            .enumerate()
            .filter(|(idx, player)| {
                *idx != own_player_idx
                    && match (own_team, normalized_team(player)) {
                        (Some(ot), Some(pt)) => pt != ot,
                        _ => true,
                    }
            })
            .map(|(_, player)| player)
            .collect(),
    }
}

/// Compact top-bar matchup title for a replay.
///
/// 1v1 from the player's side reads `vs. Opponent`; a spectated 1v1 shows both
/// players. 2v2 groups the two teams as `A, B vs C, D`. FFA uses one initial
/// per player to keep the bar compact.
pub fn format_matchup_title(
    snapshot: &MatchSnapshot,
    preferred_player: &str,
    display_name: impl Fn(&str) -> String,
) -> String {
    let players = &snapshot.meta.players;
    if players.is_empty() {
        return "Match".to_owned();
    }
    if players.len() == 2 {
        let names: Vec<String> = players.iter().map(|p| display_name(&p.name)).collect();
        return match find_own_player_index(snapshot, preferred_player) {
            Some(own_idx) => {
                let opponents: Vec<String> = names
                    .into_iter()
                    .enumerate()
                    .filter(|(idx, _)| *idx != own_idx)
                    .map(|(_, name)| name)
                    .collect();
                if opponents.is_empty() {
                    "Match".to_owned()
                } else {
                    format!("vs. {}", opponents.join(", "))
                }
            }
            None => names.join(" vs "),
        };
    }
    if snapshot.meta.mode == MatchMode::TwoVsTwo
        || players.len() == 4 && snapshot.meta.mode != MatchMode::Ffa
    {
        let mut teams: Vec<(String, Vec<String>)> = Vec::new();
        for player in players {
            let name = display_name(&player.name);
            let key = player.team.clone().unwrap_or_else(|| name.clone());
            if let Some((_, members)) = teams.iter_mut().find(|(team, _)| *team == key) {
                members.push(name);
            } else {
                teams.push((key, vec![name]));
            }
        }
        if teams.len() == 2 {
            return format!("{} vs {}", teams[0].1.join(", "), teams[1].1.join(", "));
        }
        let first = players
            .iter()
            .take(players.len().div_ceil(2))
            .map(|p| display_name(&p.name))
            .collect::<Vec<_>>()
            .join(", ");
        let second = players
            .iter()
            .skip(players.len().div_ceil(2))
            .map(|p| display_name(&p.name))
            .collect::<Vec<_>>()
            .join(", ");
        return if second.is_empty() {
            first
        } else {
            format!("{first} vs {second}")
        };
    }
    players
        .iter()
        .map(|player| {
            display_name(&player.name)
                .chars()
                .find(|c| c.is_alphanumeric())
                .map(|c| c.to_uppercase().collect::<String>())
                .unwrap_or_else(|| "?".to_owned())
        })
        .collect::<Vec<_>>()
        .join(" vs ")
}

/// Format an opponent display label for `own_player_idx`, applying `display_name`
/// to each opposing player individually before joining so anonymization aliases
/// each player independently without leaking raw names or team groupings.
pub fn format_opponent_label(
    snapshot: &MatchSnapshot,
    own_player_idx: usize,
    display_name: impl Fn(&str) -> String,
) -> String {
    let opponents = opposing_players(snapshot, own_player_idx);
    match opponents.as_slice() {
        [] => match snapshot.meta.mode {
            MatchMode::TwoVsTwo | MatchMode::Ffa => "Opponents".to_owned(),
            MatchMode::OneVsOne | MatchMode::Unknown => "Opponent".to_owned(),
        },
        [single] => display_name(&single.name),
        many => many
            .iter()
            .map(|player| display_name(&player.name))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::viewmodel::match_summary::MatchSummaryVM;
    use tb_domain::PatchData;

    #[test]
    fn matchup_title_handles_spectate_teams_and_ffa() {
        let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot =
            tb_grbr::parse_replay(bytes, "ranked.grbr", Some(PatchData::bundled())).unwrap();
        let first = snapshot.meta.players[0].name.clone();
        let second = snapshot.meta.players[1].name.clone();
        assert_eq!(
            format_matchup_title(&snapshot, &first, |name| name.to_owned()),
            format!("vs. {second}")
        );
        assert_eq!(
            format_matchup_title(&snapshot, "Not In Match", |name| name.to_owned()),
            format!("{first} vs {second}")
        );
        snapshot.meta.mode = MatchMode::TwoVsTwo;
        snapshot.meta.players = ["A", "B", "C", "D"]
            .into_iter()
            .enumerate()
            .map(|(idx, name)| PlayerMeta {
                id: format!("p{idx}"),
                name: name.to_owned(),
                team: Some(if idx < 2 { "0" } else { "1" }.to_owned()),
                mmr: None,
                mmr_delta: None,
                is_ranked: None,
            })
            .collect();
        assert_eq!(
            format_matchup_title(&snapshot, "A", |name| name.to_owned()),
            "A, B vs C, D"
        );
        snapshot.meta.mode = MatchMode::Ffa;
        assert_eq!(
            format_matchup_title(&snapshot, "A", |name| name.to_owned()),
            "A vs B vs C vs D"
        );
    }

    #[test]
    fn infers_local_player_from_majority_of_matches() {
        let pairs = [
            ("Kyle", "TheGoonGoblin"),
            ("yagogm100", "Kyle"),
            ("Kyle", "Stormlight"),
        ];
        assert_eq!(infer_local_player_name(pairs), Some("Kyle".to_owned()));
        assert_eq!(infer_local_player_name([("Kyle", "A")]), None);
    }

    #[test]
    fn opposing_players_excludes_allies_in_2v2_and_includes_all_others_in_ffa() {
        let player = |id: &str, name: &str, team: Option<&str>| PlayerMeta {
            id: id.to_owned(),
            name: name.to_owned(),
            team: team.map(str::to_owned),
            mmr: None,
            mmr_delta: None,
            is_ranked: None,
        };
        let base = tb_grbr::parse_replay(
            include_bytes!("../../../../fixtures/replays/ranked-2379.grbr"),
            "ranked-2379.grbr",
            Some(PatchData::bundled()),
        )
        .unwrap();
        let make_snap = |mode: MatchMode, players: Vec<PlayerMeta>| {
            let mut snap = base.clone();
            snap.meta.mode = mode;
            snap.meta.map_id = None;
            snap.meta.players = players;
            snap.meta.result = tb_domain::MatchResult {
                winner_player_ids: Vec::new(),
                conceded_by: None,
                settled: false,
            };
            snap.rounds.clear();
            snap
        };

        // 2v2 with confirmed teams: ally at index 1 must never appear as opponent.
        let snap_2v2 = make_snap(
            MatchMode::TwoVsTwo,
            vec![
                player("p0", "Self", Some("A")),
                player("p1", "Ally", Some("A")),
                player("p2", "EnemyOne", Some("B")),
                player("p3", "EnemyTwo", Some("B")),
            ],
        );
        let opps: Vec<&str> = opposing_players(&snap_2v2, 0)
            .into_iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(opps, vec!["EnemyOne", "EnemyTwo"]);

        let summary = MatchSummaryVM::from_snapshot("k".to_owned(), &snap_2v2, None, 0, "Self");
        assert_eq!(summary.opponent_name, "EnemyOne");
        assert_ne!(summary.opponent_name, "Ally");

        // Anonymization is applied per opposing player before joining.
        let label = format_opponent_label(&snap_2v2, 0, |name| format!("anon:{name}"));
        assert_eq!(label, "anon:EnemyOne, anon:EnemyTwo");

        // 2v2 with missing team metadata: never guess an ally as opponent.
        let snap_2v2_unconfirmed = make_snap(
            MatchMode::TwoVsTwo,
            vec![
                player("p0", "Self", None),
                player("p1", "MaybeAlly", None),
                player("p2", "Other1", None),
                player("p3", "Other2", None),
            ],
        );
        assert!(opposing_players(&snap_2v2_unconfirmed, 0).is_empty());
        assert_eq!(
            format_opponent_label(&snap_2v2_unconfirmed, 0, |name| format!("anon:{name}")),
            "Opponents"
        );
        let unconfirmed_summary =
            MatchSummaryVM::from_snapshot("k".to_owned(), &snap_2v2_unconfirmed, None, 0, "Self");
        assert_eq!(unconfirmed_summary.opponent_name, "Opponent");

        // FFA: all other players are opponents.
        let snap_ffa = make_snap(
            MatchMode::Ffa,
            vec![
                player("p0", "Self", None),
                player("p1", "Rival1", None),
                player("p2", "Rival2", None),
                player("p3", "Rival3", None),
            ],
        );
        let ffa_opps: Vec<&str> = opposing_players(&snap_ffa, 0)
            .into_iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(ffa_opps, vec!["Rival1", "Rival2", "Rival3"]);
        assert_eq!(
            format_opponent_label(&snap_ffa, 0, |name| format!("anon:{name}")),
            "anon:Rival1, anon:Rival2, anon:Rival3"
        );
    }
}
