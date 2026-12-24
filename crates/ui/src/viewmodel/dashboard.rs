//! Aggregated dashboard KPIs.

use super::match_summary::{MatchOutcome, MatchSummaryVM};
use super::unit_stats::{UnitStatVM, compute_unit_stats, is_chaff, pick_rate_pct};

/// Aggregated KPI metrics for the Dashboard header.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DashboardKpisVM {
    pub total_replays: usize,
    pub sparkline: Vec<usize>,
    pub wins: usize,
    pub losses: usize,
    pub win_rate_pct: Option<u32>,
    pub ranked_wins: usize,
    pub ranked_losses: usize,
    pub ranked_win_rate_pct: Option<u32>,
    pub casual_wins: usize,
    pub casual_losses: usize,
    pub casual_win_rate_pct: Option<u32>,
    pub current_ranked_mmr: Option<i32>,
    pub ranked_mmr_delta: Option<i32>,
    #[serde(default)]
    pub peak_ranked_mmr: Option<i32>,
    #[serde(default)]
    pub peak_ranked_mmr_7d: Option<i32>,
    pub ranked_mmr_progression: Vec<i32>,
    pub most_played_units: Vec<UnitStatVM>,
    pub chaff_stats: Vec<UnitStatVM>,
    pub chaff_pick_rate_pct: u32,
    pub recent_form: Vec<MatchOutcome>,
    pub avg_rounds: Option<f64>,
}

/// Compute Dashboard KPIs from the current list of match summaries.
pub fn compute_dashboard_kpis(matches: &[MatchSummaryVM]) -> DashboardKpisVM {
    let total_replays = matches.len();
    let mut wins = 0usize;
    let mut losses = 0usize;
    let mut ranked_wins = 0usize;
    let mut ranked_losses = 0usize;
    let mut casual_wins = 0usize;
    let mut casual_losses = 0usize;
    let mut rounds_sum = 0usize;
    let mut rounds_n = 0usize;
    let mut chaff_matches = 0;

    for m in matches {
        match m.outcome {
            MatchOutcome::Win => {
                wins += 1;
                match m.is_ranked {
                    Some(true) => ranked_wins += 1,
                    Some(false) => casual_wins += 1,
                    None => {}
                }
            }
            MatchOutcome::Loss => {
                losses += 1;
                match m.is_ranked {
                    Some(true) => ranked_losses += 1,
                    Some(false) => casual_losses += 1,
                    None => {}
                }
            }
            _ => {}
        }
        if let Some(r) = m.rounds_count {
            rounds_sum += r;
            rounds_n += 1;
            chaff_matches += usize::from(m.all_player_unit_ids.iter().any(|(id, _)| is_chaff(id)));
        }
    }

    let decided = wins + losses;
    let win_rate_pct = (decided > 0).then(|| ((wins * 100) / decided) as u32);
    let ranked_decided = ranked_wins + ranked_losses;
    let ranked_win_rate_pct =
        (ranked_decided > 0).then(|| ((ranked_wins * 100) / ranked_decided) as u32);
    let casual_decided = casual_wins + casual_losses;
    let casual_win_rate_pct =
        (casual_decided > 0).then(|| ((casual_wins * 100) / casual_decided) as u32);
    let avg_rounds = (rounds_n > 0).then(|| rounds_sum as f64 / rounds_n as f64);

    // Chronological ranked MMR progression (oldest -> newest, up to 12 points).
    let mut ranked_mmr_points: Vec<(Option<u64>, usize, i32, Option<i32>)> = matches
        .iter()
        .enumerate()
        .filter(|(_, m)| m.is_ranked == Some(true))
        .filter_map(|(idx, m)| {
            m.player_mmr
                .map(|mmr| (m.played_unix, idx, mmr, m.player_mmr_delta))
        })
        .collect();
    ranked_mmr_points.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let ranked_mmr_progression: Vec<i32> = ranked_mmr_points
        .iter()
        .rev()
        .take(12)
        .rev()
        .map(|(_, _, mmr, _)| *mmr)
        .collect();
    let current_ranked_mmr = ranked_mmr_progression.last().copied();
    let seven_days = 7 * 86_400u64;
    let latest_ts = ranked_mmr_points.last().and_then(|(ts, _, _, _)| *ts);
    let window_7d: Vec<(i32, Option<i32>)> = ranked_mmr_points
        .iter()
        .filter(|(ts, _, _, _)| match (latest_ts, ts) {
            (Some(max_ts), Some(t)) => max_ts.saturating_sub(*t) <= seven_days,
            _ => true,
        })
        .map(|(_, _, mmr, delta)| (*mmr, *delta))
        .collect();
    let ranked_mmr_delta = match window_7d.as_slice() {
        [first, .., last] => Some(last.0 - first.0),
        [only] => only.1,
        [] => None,
    };
    let peak_ranked_mmr = ranked_mmr_points.iter().map(|(_, _, mmr, _)| *mmr).max();
    let peak_ranked_mmr_7d = window_7d.iter().map(|(mmr, _)| *mmr).max();

    let (chaff_stats, mut most_played_units): (Vec<_>, Vec<_>) = compute_unit_stats(matches)
        .into_iter()
        .partition(|unit| is_chaff(&unit.unit_id));
    most_played_units.truncate(3);

    let recent_form: Vec<MatchOutcome> = matches
        .iter()
        .filter(|m| matches!(m.outcome, MatchOutcome::Win | MatchOutcome::Loss))
        .take(8)
        .map(|m| m.outcome)
        .collect();

    // Build a 7-bucket sparkline from timestamps or fallback distribution.
    let sparkline = build_sparkline(matches);

    DashboardKpisVM {
        total_replays,
        sparkline,
        wins,
        losses,
        win_rate_pct,
        ranked_wins,
        ranked_losses,
        ranked_win_rate_pct,
        casual_wins,
        casual_losses,
        casual_win_rate_pct,
        current_ranked_mmr,
        ranked_mmr_delta,
        peak_ranked_mmr,
        peak_ranked_mmr_7d,
        ranked_mmr_progression,
        most_played_units,
        chaff_stats,
        chaff_pick_rate_pct: pick_rate_pct(chaff_matches, rounds_n),
        recent_form,
        avg_rounds,
    }
}

fn build_sparkline(matches: &[MatchSummaryVM]) -> Vec<usize> {
    const BUCKETS: usize = 7;
    let mut counts = vec![0usize; BUCKETS];
    let timestamps: Vec<u64> = matches.iter().filter_map(|m| m.played_unix).collect();
    if timestamps.is_empty() {
        if !matches.is_empty() {
            counts[BUCKETS - 1] = matches.len();
        }
        return counts;
    }
    let max_ts = *timestamps.iter().max().unwrap_or(&0);
    let day = 86_400u64;
    for ts in timestamps {
        let days_ago = max_ts.saturating_sub(ts) / day;
        if (days_ago as usize) < BUCKETS {
            let idx = BUCKETS - 1 - (days_ago as usize);
            counts[idx] += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    use tb_domain::PatchData;

    fn queued(outcome: MatchOutcome, is_ranked: Option<bool>) -> MatchSummaryVM {
        let mut summary = MatchSummaryVM::from_file_entry("a".into(), "a.grbr", None, 0, "");
        summary.outcome = outcome;
        summary.is_ranked = is_ranked;
        summary
    }

    #[test]
    fn unknown_queue_counts_in_totals_but_not_in_ranked_or_casual() {
        let kpis = compute_dashboard_kpis(&[
            queued(MatchOutcome::Win, Some(true)),
            queued(MatchOutcome::Loss, Some(false)),
            queued(MatchOutcome::Loss, None),
            queued(MatchOutcome::Win, None),
        ]);
        assert_eq!((kpis.wins, kpis.losses), (2, 2));
        assert_eq!((kpis.ranked_wins, kpis.ranked_losses), (1, 0));
        assert_eq!((kpis.casual_wins, kpis.casual_losses), (0, 1));
        assert_eq!(kpis.casual_win_rate_pct, Some(0));
    }

    #[test]
    fn dashboard_counts_chaff_separately_from_core_units() {
        let mut both = MatchSummaryVM::from_file_entry("a".into(), "a.grbr", None, 0, "");
        both.rounds_count = Some(3);
        both.outcome = MatchOutcome::Win;
        let patch = PatchData::bundled();
        both.all_player_unit_ids = ["10", "9", "6"]
            .map(|id| (id.to_owned(), patch.unit(id).unwrap().name.clone()))
            .to_vec();
        let mut one = both.clone();
        one.outcome = MatchOutcome::Loss;
        one.all_player_unit_ids.retain(|(id, _)| id == "10");
        let mut neither = one.clone();
        neither.all_player_unit_ids.clear();
        let kpis = compute_dashboard_kpis(&[both, one, neither]);

        assert_eq!(kpis.most_played_units.len(), 1);
        assert_eq!(kpis.most_played_units[0].name, "Wasp");
        assert_eq!(kpis.chaff_pick_rate_pct, 66);
        let chaff: Vec<_> = kpis
            .chaff_stats
            .iter()
            .map(|u| (u.name.as_str(), u.picks, u.pick_rate_pct, u.win_rate_pct))
            .collect();
        assert_eq!(
            chaff,
            [("Crawler", 2, 66, Some(50)), ("Fang", 1, 33, Some(100))]
        );
    }
}
