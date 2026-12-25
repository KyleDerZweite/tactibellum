//! One match entry for the match list, built from a file name or a parsed replay.

use std::collections::{BTreeMap, BTreeSet};

use tb_domain::{Catalog, CatalogKind, MatchMode, MatchSnapshot, Text, msg, text};

use crate::i18n::translate;

use super::players::{find_own_player_index, opposing_players};

/// One match entry for the Dashboard list and Quick-Replay-Switcher.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchSummaryVM {
    /// Internal key (file path on desktop, or synthetic key in web/demo mode). Never rendered.
    pub key: String,
    pub player_name: String,
    pub opponent_name: String,
    pub player_mmr: Option<i32>,
    pub player_mmr_delta: Option<i32>,
    pub opponent_mmr: Option<i32>,
    pub outcome: MatchOutcome,
    pub played_label: Text,
    pub played_tooltip: Text,
    pub played_unix: Option<u64>,
    pub rounds_count: Option<usize>,
    pub player_end_hp: Option<i64>,
    pub opponent_end_hp: Option<i64>,
    pub player_core_units: Vec<CoreUnitBadge>,
    pub opponent_core_units: Vec<CoreUnitBadge>,
    /// All distinct unit IDs deployed across every round (for accurate filtering & KPIs).
    pub all_player_unit_ids: Vec<(String, String)>,
    pub all_opponent_unit_ids: Vec<(String, String)>,
    pub player_specialist: Option<String>,
    pub mode_label: String,
    /// Structured match mode for mode filters.
    pub mode: MatchMode,
    /// `None` when the replay and logs carry no queue type, as in older matches.
    pub is_ranked: Option<bool>,
    /// True when the configured player is not in this match (spectator perspective).
    pub is_spectated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MatchOutcome {
    Win,
    Loss,
    Draw,
    Unknown,
}

impl MatchOutcome {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Win => msg!("WIN"),
            Self::Loss => msg!("LOSS"),
            Self::Draw => msg!("DRAW"),
            Self::Unknown => msg!("UNKNOWN"),
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Self::Win => msg!("W"),
            Self::Loss => msg!("L"),
            Self::Draw => msg!("D"),
            Self::Unknown => "·",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoreUnitBadge {
    pub unit_id: String,
    pub name: String,
    pub max_level: u8,
    pub count: usize,
}

/// Parse a raw replay filename into clean player names without ever exposing `.grbr` or IDs.
/// Handles Mechabellum format like `2379_20261203--68178406_[Kyle]VS[TheGoonGoblin].grbr`.
pub fn parse_players_from_filename(file_name: &str) -> (String, String) {
    let stem = file_name
        .strip_suffix(".grbr")
        .or_else(|| file_name.strip_suffix(".GRBR"))
        .or_else(|| file_name.strip_suffix(".xml"))
        .unwrap_or(file_name);
    if let Some((left, right)) = stem.split_once("]VS[") {
        let p1 = left.rsplit_once('[').map_or(left, |(_, name)| name).trim();
        let p2 = right.split_once(']').map_or(right, |(name, _)| name).trim();
        if !p1.is_empty() && !p2.is_empty() {
            return (p1.to_owned(), p2.to_owned());
        }
    }
    if let Some((left, right)) = stem.split_once("_vs_") {
        let p1 = left.trim();
        let p2 = right.trim();
        if !p1.is_empty() && !p2.is_empty() {
            return (p1.to_owned(), p2.to_owned());
        }
    }
    (msg!("Commander").to_owned(), msg!("Opponent").to_owned())
}

/// Format a unix timestamp as a relative label (`Just now`, `2h ago`, `3d ago`, etc.).
fn format_relative_time(modified_unix: Option<u64>, now_unix: u64) -> (Text, Text) {
    let Some(ts) = modified_unix else {
        return (text!("Recent"), text!("Local replay"));
    };
    let tooltip = text!("Recorded {}", ts);
    if now_unix <= ts {
        return (text!("Just now"), tooltip);
    }
    let diff = now_unix - ts;
    let label = if diff < 60 {
        text!("Just now")
    } else if diff < 3600 {
        text!("{}m ago", diff / 60)
    } else if diff < 86_400 {
        text!("{}h ago", diff / 3600)
    } else if diff < 86_400 * 30 {
        text!("{}d ago", diff / 86_400)
    } else {
        text!("{}mo ago", diff / (86_400 * 30))
    };
    (label, tooltip)
}

/// A recorded value that reads the same in every language.
fn verbatim(value: &str) -> Text {
    Text::new("{}", vec![value.into()])
}

/// Player name for display. The placeholder names stay English in the data, where the player
/// lookup compares them.
pub(crate) fn shown_player_name(name: &str) -> &str {
    match name {
        "Commander" | "Opponent" => translate(name),
        _ => name,
    }
}

/// Order the match list by recording time. Matches without a time go last.
pub fn sort_newest_first(matches: &mut [MatchSummaryVM]) {
    matches.sort_by_key(|summary| std::cmp::Reverse(summary.played_unix));
}

impl MatchSummaryVM {
    /// Outcome label. "SPECTATE" is reserved for matches without the local player.
    pub(crate) fn badge(&self) -> &'static str {
        if self.is_spectated && self.outcome == MatchOutcome::Unknown {
            msg!("SPECTATE")
        } else {
            self.outcome.badge()
        }
    }

    /// Build a lightweight summary from a desktop file entry before the replay is parsed.
    pub fn from_file_entry(
        path: String,
        file_name: &str,
        modified_unix: Option<u64>,
        now_unix: u64,
        preferred_player: &str,
    ) -> Self {
        let (p1, p2) = parse_players_from_filename(file_name);
        let needle = preferred_player.trim().to_lowercase();
        let (player_name, opponent_name) = if !needle.is_empty() && p2.to_lowercase() == needle {
            (p2, p1)
        } else {
            (p1, p2)
        };
        let (played_label, played_tooltip) = format_relative_time(modified_unix, now_unix);
        Self {
            key: path,
            player_name,
            opponent_name,
            player_mmr: None,
            player_mmr_delta: None,
            opponent_mmr: None,
            outcome: MatchOutcome::Unknown,
            played_label,
            played_tooltip,
            played_unix: modified_unix,
            rounds_count: None,
            player_end_hp: None,
            opponent_end_hp: None,
            player_core_units: Vec::new(),
            opponent_core_units: Vec::new(),
            all_player_unit_ids: Vec::new(),
            all_opponent_unit_ids: Vec::new(),
            player_specialist: None,
            mode_label: msg!("Match").to_owned(),
            mode: MatchMode::Unknown,
            is_ranked: None,
            is_spectated: false,
        }
    }

    /// Build a rich summary from a parsed `MatchSnapshot`.
    pub fn from_snapshot(
        key: String,
        snapshot: &MatchSnapshot,
        modified_unix: Option<u64>,
        now_unix: u64,
        preferred_player: &str,
    ) -> Self {
        let participant = find_own_player_index(snapshot, preferred_player);
        let own_idx = participant.unwrap_or(0);
        let own = snapshot.meta.players.get(own_idx);
        // Spectated matches keep a display perspective but never count as the user's result.
        let participant_own = own.filter(|_| participant.is_some());
        let opp = opposing_players(snapshot, own_idx).into_iter().next();

        let player_name = own.map_or_else(|| msg!("Commander").to_owned(), |p| p.name.clone());
        let opponent_name = opp.map_or_else(|| msg!("Opponent").to_owned(), |p| p.name.clone());

        let outcome = match participant_own {
            Some(p) if snapshot.meta.result.winner_player_ids.contains(&p.id) => MatchOutcome::Win,
            Some(_) if !snapshot.meta.result.winner_player_ids.is_empty() => MatchOutcome::Loss,
            _ => MatchOutcome::Unknown,
        };

        let (played_label, played_tooltip) = if let Some(ts) = modified_unix {
            format_relative_time(Some(ts), now_unix)
        } else if let Some(played_at) = &snapshot.meta.played_at {
            (verbatim(played_at), verbatim(played_at))
        } else {
            (text!("Loaded"), text!("Loaded replay"))
        };

        let last_round = snapshot.rounds.last();
        let end_hp = |player_id: &str| -> Option<i64> {
            let round = last_round?;
            round
                .outcome
                .as_ref()
                .and_then(|o| o.player(player_id))
                .and_then(|p| p.reactor_hp_after)
        };

        let player_end_hp = own.and_then(|p| end_hp(&p.id));
        let opponent_end_hp = opp.and_then(|p| end_hp(&p.id));

        let player_core_units = own
            .map(|p| extract_core_units(snapshot, &p.id, 4))
            .unwrap_or_default();
        let opponent_core_units = opp
            .map(|p| extract_core_units(snapshot, &p.id, 4))
            .unwrap_or_default();
        let all_player_unit_ids = own
            .map(|p| extract_all_unit_ids(snapshot, &p.id))
            .unwrap_or_default();
        let all_opponent_unit_ids = opp
            .map(|p| extract_all_unit_ids(snapshot, &p.id))
            .unwrap_or_default();

        let mode_label = match snapshot.meta.mode {
            MatchMode::OneVsOne => "1v1",
            MatchMode::TwoVsTwo => "2v2",
            MatchMode::Ffa => msg!("4 Player"),
            MatchMode::Unknown => msg!("Match"),
        }
        .to_owned();

        let catalog = Catalog::bundled();
        let specialist_of = |player_id: &str| -> Option<String> {
            let sid = snapshot
                .rounds
                .first()?
                .players
                .get(player_id)?
                .specialist_id
                .as_deref()?;
            Some(catalog.lookup(CatalogKind::Specialist, sid, None).name)
        };
        let player_specialist = own.and_then(|p| specialist_of(&p.id));

        let player_mmr = participant_own.and_then(|p| p.mmr);
        let player_mmr_delta = participant_own.and_then(|p| p.mmr_delta);
        let is_ranked = participant_own.and_then(|p| p.is_ranked);

        Self {
            key,
            player_name,
            opponent_name,
            player_mmr,
            player_mmr_delta,
            opponent_mmr: opp.and_then(|p| p.mmr),
            outcome,
            played_label,
            played_tooltip,
            played_unix: modified_unix,
            rounds_count: Some(snapshot.rounds.len()),
            player_end_hp,
            opponent_end_hp,
            player_core_units,
            opponent_core_units,
            all_player_unit_ids,
            all_opponent_unit_ids,
            player_specialist,
            mode_label,
            mode: snapshot.meta.mode,
            is_ranked,
            is_spectated: participant.is_none(),
        }
    }
}

fn extract_core_units(
    snapshot: &MatchSnapshot,
    player_id: &str,
    limit: usize,
) -> Vec<CoreUnitBadge> {
    let Some(last) = snapshot.rounds.last() else {
        return Vec::new();
    };
    let Some(state) = last.players.get(player_id) else {
        return Vec::new();
    };
    let catalog = Catalog::bundled();
    let mut counts: BTreeMap<String, (usize, u8)> = BTreeMap::new();
    for unit in &state.units {
        let entry = counts.entry(unit.unit_id.clone()).or_insert((0, 1));
        entry.0 += 1;
        entry.1 = entry.1.max(unit.level);
    }
    let mut items: Vec<CoreUnitBadge> = counts
        .into_iter()
        .map(|(unit_id, (count, max_level))| {
            let name = catalog.lookup(CatalogKind::Unit, &unit_id, None).name;
            CoreUnitBadge {
                unit_id,
                name,
                max_level,
                count,
            }
        })
        .collect();
    items.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.max_level.cmp(&a.max_level))
            .then_with(|| a.name.cmp(&b.name))
    });
    items.truncate(limit);
    items
}

fn extract_all_unit_ids(snapshot: &MatchSnapshot, player_id: &str) -> Vec<(String, String)> {
    let catalog = Catalog::bundled();
    let mut ids = BTreeSet::new();
    for round in &snapshot.rounds {
        if let Some(state) = round.players.get(player_id) {
            for unit in &state.units {
                ids.insert(unit.unit_id.clone());
            }
        }
    }
    ids.into_iter()
        .map(|id| {
            let name = catalog.lookup(CatalogKind::Unit, &id, None).name;
            (id, name)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    use tb_domain::PatchData;

    #[test]
    fn parses_mechabellum_replay_filenames_without_leaking_extension() {
        let (p1, p2) =
            parse_players_from_filename("2379_20261203--68178406_[Kyle]VS[TheGoonGoblin].grbr");
        assert_eq!(p1, "Kyle");
        assert_eq!(p2, "TheGoonGoblin");
    }

    #[test]
    fn spectated_match_has_no_outcome_or_rating() {
        let bytes = include_bytes!("../../../../fixtures/replays/ranked-2379.grbr");
        let mut snapshot =
            tb_grbr::parse_replay(bytes, "ranked-2379.grbr", Some(PatchData::bundled())).unwrap();
        snapshot.meta.result.winner_player_ids = vec![snapshot.meta.players[0].id.clone()];
        snapshot.meta.players[0].mmr = Some(2300);
        let first = snapshot.meta.players[0].name.clone();

        let own = MatchSummaryVM::from_snapshot("k".into(), &snapshot, None, 0, &first);
        assert_eq!(own.outcome, MatchOutcome::Win);
        assert_eq!(own.player_mmr, Some(2300));

        let spectated =
            MatchSummaryVM::from_snapshot("k".into(), &snapshot, None, 0, "Not In This Match");
        assert_eq!(spectated.outcome, MatchOutcome::Unknown);
        assert_eq!(spectated.badge(), "SPECTATE");
        assert!(spectated.is_spectated);
        assert_eq!(spectated.player_mmr, None);
        assert_eq!(spectated.is_ranked, None);

        // An own match without a recorded winner is not a spectated one.
        snapshot.meta.result.winner_player_ids.clear();
        let undecided = MatchSummaryVM::from_snapshot("k".into(), &snapshot, None, 0, &first);
        assert!(!undecided.is_spectated);
        assert_ne!(undecided.badge(), "SPECTATE");
    }

    #[test]
    fn match_list_puts_the_newest_match_first_and_undated_last() {
        let entry = |key: &str, played| {
            MatchSummaryVM::from_file_entry(key.into(), "[A]VS[B].grbr", played, 100, "A")
        };
        let mut list = [
            entry("undated", None),
            entry("old", Some(10)),
            entry("new", Some(20)),
        ];
        sort_newest_first(&mut list);
        assert_eq!(
            list.each_ref().map(|m| m.key.as_str()),
            ["new", "old", "undated"]
        );
    }
}
