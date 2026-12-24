//! Pick and win rates per unit and specialist, plus the unit tier list.

use std::collections::BTreeMap;

use super::match_summary::{MatchOutcome, MatchSummaryVM};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UnitStatVM {
    pub unit_id: String,
    pub name: String,
    pub picks: usize,
    pub pick_rate_pct: u32,
    pub win_rate_pct: Option<u32>,
    pub wins: usize,
    pub decided: usize,
}

pub(crate) fn is_chaff(unit_id: &str) -> bool {
    matches!(unit_id, "10" | "9")
}

#[derive(Default)]
struct PickCounts {
    picks: usize,
    wins: usize,
    decided: usize,
}

impl PickCounts {
    fn record(&mut self, outcome: MatchOutcome) {
        self.picks += 1;
        self.wins += usize::from(outcome == MatchOutcome::Win);
        self.decided += usize::from(matches!(outcome, MatchOutcome::Win | MatchOutcome::Loss));
    }

    fn win_rate_pct(&self) -> Option<u32> {
        (self.wins * 100)
            .checked_div(self.decided)
            .map(|pct| pct as u32)
    }
}

pub(super) fn pick_rate_pct(picks: usize, matches: usize) -> u32 {
    (picks * 100).checked_div(matches).unwrap_or_default() as u32
}

pub(crate) fn compute_unit_stats(matches: &[MatchSummaryVM]) -> Vec<UnitStatVM> {
    let mut unit_picks: BTreeMap<&str, (&str, PickCounts)> = BTreeMap::new();
    let mut parsed_replays = 0;
    for m in matches.iter().filter(|m| m.rounds_count.is_some()) {
        parsed_replays += 1;
        for (id, name) in &m.all_player_unit_ids {
            unit_picks
                .entry(id)
                .or_insert_with(|| (name, PickCounts::default()))
                .1
                .record(m.outcome);
        }
    }

    let mut stats: Vec<_> = unit_picks
        .into_iter()
        .map(|(id, (name, counts))| UnitStatVM {
            unit_id: id.to_owned(),
            name: name.to_owned(),
            picks: counts.picks,
            pick_rate_pct: pick_rate_pct(counts.picks, parsed_replays),
            win_rate_pct: counts.win_rate_pct(),
            wins: counts.wins,
            decided: counts.decided,
        })
        .collect();
    stats.sort_by(|a, b| b.picks.cmp(&a.picks).then_with(|| a.name.cmp(&b.name)));
    stats
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tier {
    S,
    A,
    B,
    C,
}

impl Tier {
    pub(crate) const ALL: [Tier; 4] = [Tier::S, Tier::A, Tier::B, Tier::C];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Tier::S => "S",
            Tier::A => "A",
            Tier::B => "B",
            Tier::C => "C",
        }
    }
}

/// Units need at least this many decided matches to be ranked.
pub(crate) const TIER_MIN_DECIDED: usize = 2;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TierEntryVM {
    pub unit_id: String,
    pub name: String,
    pub tier: Tier,
    pub score: f64,
}

/// Ranks units into S/A/B/C tiers. The score is the Laplace-smoothed win rate
/// `(wins + 2) / (decided + 4)` plus a small pick-rate bonus, so one lucky win
/// cannot reach S. Units below [`TIER_MIN_DECIDED`] are left out.
/// Returns entries sorted by tier, then score descending, then name.
pub(crate) fn compute_unit_tiers(stats: &[UnitStatVM]) -> Vec<TierEntryVM> {
    let mut tiers: Vec<_> = stats
        .iter()
        .filter(|unit| unit.decided >= TIER_MIN_DECIDED)
        .map(|unit| {
            let smoothed = (unit.wins as f64 + 2.0) / (unit.decided as f64 + 4.0);
            let score = smoothed + 0.1 * f64::from(unit.pick_rate_pct) / 100.0;
            let tier = match score {
                s if s >= 0.62 => Tier::S,
                s if s >= 0.54 => Tier::A,
                s if s >= 0.46 => Tier::B,
                _ => Tier::C,
            };
            TierEntryVM {
                unit_id: unit.unit_id.clone(),
                name: unit.name.clone(),
                tier,
                score,
            }
        })
        .collect();
    tiers.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| b.score.total_cmp(&a.score))
            .then_with(|| a.name.cmp(&b.name))
    });
    tiers
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpecialistStatVM {
    pub name: String,
    pub picks: usize,
    pub win_rate_pct: Option<u32>,
}

pub(crate) fn compute_specialist_stats(matches: &[MatchSummaryVM]) -> Vec<SpecialistStatVM> {
    let mut picks: BTreeMap<&str, PickCounts> = BTreeMap::new();
    for m in matches {
        if let Some(name) = &m.player_specialist {
            picks.entry(name).or_default().record(m.outcome);
        }
    }
    let mut stats: Vec<_> = picks
        .into_iter()
        .map(|(name, counts)| SpecialistStatVM {
            name: name.to_owned(),
            picks: counts.picks,
            win_rate_pct: counts.win_rate_pct(),
        })
        .collect();
    stats.sort_by(|a, b| b.picks.cmp(&a.picks).then_with(|| a.name.cmp(&b.name)));
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_stat(id: &str, wins: usize, decided: usize, pick_rate_pct: u32) -> UnitStatVM {
        UnitStatVM {
            unit_id: id.to_owned(),
            name: format!("Unit {id}"),
            picks: decided,
            pick_rate_pct,
            win_rate_pct: (wins * 100).checked_div(decided).map(|p| p as u32),
            wins,
            decided,
        }
    }

    #[test]
    fn tiers_use_laplace_smoothing_and_skip_low_samples() {
        let stats = [
            unit_stat("lucky", 1, 1, 10),
            unit_stat("strong", 9, 10, 80),
            unit_stat("solid", 6, 10, 40),
            unit_stat("tied_b", 5, 10, 0),
            unit_stat("tied_a", 5, 10, 0),
            unit_stat("weak", 1, 10, 50),
        ];
        let tiers = compute_unit_tiers(&stats);
        let order: Vec<_> = tiers.iter().map(|t| (t.unit_id.as_str(), t.tier)).collect();
        assert_eq!(
            order,
            [
                ("strong", Tier::S),
                ("solid", Tier::A),
                ("tied_a", Tier::B),
                ("tied_b", Tier::B),
                ("weak", Tier::C),
            ]
        );
        assert_eq!(compute_unit_tiers(&stats), tiers);
    }
}
