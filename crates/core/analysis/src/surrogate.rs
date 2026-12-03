//! Local 1v1 match-win estimates from pre-fight deployment state.

use tb_domain::{BoardUnit, MatchSnapshot, PatchData, PlayerRoundState, RoundSnapshot, UnitStatus};

use crate::CompositionRole;
use crate::metrics::{composition, unit_value};

const LABELS: [&str; 8] = [
    "Reactor HP",
    "Army value",
    "Squad count",
    "Researched techs",
    "Total unit levels",
    "Air advantage",
    "Chaff share",
    "Late-round reactor HP",
];
const PRIOR: [f64; 8] = [1.5, 0.8, 0.15, 0.2, 0.15, 0.4, 0.2, 0.75];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundFeatures {
    pub hp_diff: f64,
    pub army_value_diff: f64,
    pub squad_count_diff: f64,
    pub tech_count_diff: f64,
    pub level_sum_diff: f64,
    pub air_advantage: f64,
    pub chaff_ratio_diff: f64,
    pub round_progress: f64,
}

impl RoundFeatures {
    pub fn from_round(
        round: &RoundSnapshot,
        own_id: &str,
        opponent_id: &str,
        patch: &PatchData,
    ) -> Option<Self> {
        if round.players.len() != 2 || own_id == opponent_id {
            return None;
        }
        Some(Self::from_states(
            round.round_number,
            round.players.get(own_id)?,
            round.players.get(opponent_id)?,
            patch,
        ))
    }

    fn from_states(
        round: u32,
        own: &PlayerRoundState,
        opponent: &PlayerRoundState,
        patch: &PatchData,
    ) -> Self {
        let own_board = composition(own, patch);
        let opp_board = composition(opponent, patch);
        let uncovered_air = |air: f64, anti_air: f64| air / (2000.0 + anti_air);
        let tech_count = |state: &PlayerRoundState| {
            state
                .units
                .iter()
                .flat_map(|u| u.tech_ids.iter().map(|id| (&u.unit_id, id)))
                .collect::<std::collections::BTreeSet<_>>()
                .len() as f64
        };
        let level_sum =
            |state: &PlayerRoundState| state.units.iter().map(|u| f64::from(u.level)).sum::<f64>();
        Self {
            hp_diff: own
                .reactor_hp
                .zip(opponent.reactor_hp)
                .map_or(0.0, |(a, b)| (a as f64 - b as f64) / 3000.0),
            army_value_diff: (own.estimated_army_value - opponent.estimated_army_value) / 2000.0,
            squad_count_diff: (own.units.len() as f64 - opponent.units.len() as f64) / 10.0,
            tech_count_diff: (tech_count(own) - tech_count(opponent)) / 6.0,
            level_sum_diff: (level_sum(own) - level_sum(opponent)) / 12.0,
            air_advantage: uncovered_air(
                own_board.values[&CompositionRole::Air],
                opp_board.values[&CompositionRole::AntiAir],
            ) - uncovered_air(
                opp_board.values[&CompositionRole::Air],
                own_board.values[&CompositionRole::AntiAir],
            ),
            chaff_ratio_diff: own_board.metrics.shares[&CompositionRole::Chaff]
                - opp_board.metrics.shares[&CompositionRole::Chaff],
            round_progress: f64::from(round) / 10.0,
        }
    }

    fn predictors(self) -> [f64; 8] {
        // Progress is shared by both players. Interacting it with HP preserves
        // complementary probabilities while letting late HP leads matter more.
        [
            self.hp_diff,
            self.army_value_diff,
            self.squad_count_diff,
            self.tech_count_diff,
            self.level_sum_diff,
            self.air_advantage,
            self.chaff_ratio_diff,
            self.round_progress * self.hp_diff,
        ]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurrogateModel {
    weights: [f64; 8],
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurrogateEval {
    pub n_matches: usize,
    pub n_rounds: usize,
    /// Training metrics. None when there are no eligible rounds.
    pub brier_score: Option<f64>,
    pub accuracy: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundPrediction {
    pub win_prob: f64,
    /// The largest signed contributions to log-odds, ranked by absolute magnitude.
    pub drivers: Vec<(String, f64)>,
}

fn round_states(
    snapshot: &MatchSnapshot,
    round_index: usize,
    own_player_idx: usize,
) -> Option<(&RoundSnapshot, &PlayerRoundState, &PlayerRoundState)> {
    if !snapshot.is_one_vs_one() || own_player_idx >= 2 {
        return None;
    }
    let round = snapshot.rounds.get(round_index)?;
    let own = round
        .players
        .get(&snapshot.meta.players[own_player_idx].id)?;
    let opponent = round
        .players
        .get(&snapshot.meta.players[1 - own_player_idx].id)?;
    Some((round, own, opponent))
}

fn sigmoid(score: f64) -> f64 {
    1.0 / (1.0 + (-score).exp())
}

impl SurrogateModel {
    pub fn prior() -> Self {
        Self { weights: PRIOR }
    }

    pub fn feature_weights(&self) -> impl Iterator<Item = (&'static str, f64)> + '_ {
        LABELS.into_iter().zip(self.weights)
    }

    /// Fit on pre-fight states of decided matches. The metrics describe the
    /// training set. One perspective per round suffices because the mirrored
    /// perspective has identical logistic loss.
    pub fn fit(snapshots: &[&MatchSnapshot]) -> (Self, SurrogateEval) {
        let patch = PatchData::bundled();
        let mut samples = Vec::new();
        let mut n_matches = 0;
        for snapshot in snapshots {
            let result = &snapshot.meta.result;
            if !snapshot.is_one_vs_one() || !result.settled {
                continue;
            }
            let [winner] = result.winner_player_ids.as_slice() else {
                continue;
            };
            let Some(winner_index) = snapshot.meta.players.iter().position(|p| p.id == *winner)
            else {
                continue;
            };
            let before = samples.len();
            for index in 0..snapshot.rounds.len() {
                if let Some((round, own, opponent)) = round_states(snapshot, index, 0) {
                    let features =
                        RoundFeatures::from_states(round.round_number, own, opponent, patch)
                            .predictors();
                    if features.iter().all(|v| v.is_finite()) {
                        samples.push((features, f64::from(winner_index == 0)));
                    }
                }
            }
            n_matches += usize::from(samples.len() > before);
        }

        let mut model = Self::prior();
        let mut eval = SurrogateEval {
            n_matches,
            n_rounds: samples.len(),
            brier_score: None,
            accuracy: None,
        };
        if samples.is_empty() {
            return (model, eval);
        }

        let n = samples.len() as f64;
        // Keep small collections near the prior, with a regularization floor.
        let penalty = 0.05 + 4.0 / n_matches as f64;
        let mean_squared_norm = samples
            .iter()
            .map(|(x, _)| x.iter().map(|v| v * v).sum::<f64>())
            .sum::<f64>()
            / n;
        let step = 1.0 / (penalty + 0.25 * mean_squared_norm);
        for _ in 0..80 {
            let mut gradient = [0.0; 8];
            for (x, target) in &samples {
                let error = sigmoid(model.score(*x)) - target;
                for (g, value) in gradient.iter_mut().zip(x) {
                    *g += error * value;
                }
            }
            for (i, weight) in model.weights.iter_mut().enumerate() {
                *weight -= step * (gradient[i] / n + penalty * (*weight - PRIOR[i]));
            }
            // Project the HP and army coefficients to maintain monotonicity.
            for i in [0, 1, 7] {
                model.weights[i] = model.weights[i].max(0.01);
            }
        }

        let (mut brier, mut correct) = (0.0, 0.0);
        for (x, target) in samples {
            let p = sigmoid(model.score(x));
            brier += (p - target).powi(2);
            correct += if p == 0.5 {
                0.5
            } else {
                f64::from((p > 0.5) == (target == 1.0))
            };
        }
        eval.brier_score = Some(brier / n);
        eval.accuracy = Some(correct / n);
        (model, eval)
    }

    fn score(&self, x: [f64; 8]) -> f64 {
        self.weights.iter().zip(x).map(|(w, v)| w * v).sum()
    }

    fn round_predictors(
        snapshot: &MatchSnapshot,
        round_index: usize,
        own_player_idx: usize,
    ) -> Option<[f64; 8]> {
        let (round, own, opponent) = round_states(snapshot, round_index, own_player_idx)?;
        let x = RoundFeatures::from_states(round.round_number, own, opponent, PatchData::bundled())
            .predictors();
        x.iter().all(|v| v.is_finite()).then_some(x)
    }

    pub fn predict_round(
        &self,
        snapshot: &MatchSnapshot,
        round_index: usize,
        own_player_idx: usize,
    ) -> Option<RoundPrediction> {
        let x = Self::round_predictors(snapshot, round_index, own_player_idx)?;
        let mut drivers = LABELS
            .into_iter()
            .zip(self.weights.iter().zip(x).map(|(w, v)| w * v))
            .collect::<Vec<_>>();
        drivers.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        Some(RoundPrediction {
            win_prob: sigmoid(self.score(x)),
            drivers: drivers
                .into_iter()
                .take(3)
                .map(|(label, value)| (label.to_owned(), value))
                .collect(),
        })
    }

    pub fn predict_match_curve(
        &self,
        snapshot: &MatchSnapshot,
        own_player_idx: usize,
    ) -> Vec<(u32, f64)> {
        snapshot
            .rounds
            .iter()
            .enumerate()
            .filter_map(|(i, round)| {
                let x = Self::round_predictors(snapshot, i, own_player_idx)?;
                Some((round.round_number, sigmoid(self.score(x))))
            })
            .collect()
    }

    /// Add one level-one, unteched squad to the current deployment for free.
    pub fn what_if_add_unit(
        &self,
        snapshot: &MatchSnapshot,
        round_index: usize,
        own_player_idx: usize,
        unit_id: &str,
        patch: &PatchData,
    ) -> Option<f64> {
        patch.unit(unit_id)?;
        let (round, own, opponent) = round_states(snapshot, round_index, own_player_idx)?;
        let probability = |state| {
            sigmoid(self.score(
                RoundFeatures::from_states(round.round_number, state, opponent, patch).predictors(),
            ))
        };
        let before = probability(own);
        let mut augmented = own.clone();
        let unit = BoardUnit {
            instance_id: String::new(),
            unit_id: unit_id.to_owned(),
            level: 1,
            x: 0.0,
            y: 0.0,
            orientation: None,
            position_known: false,
            tech_ids: Vec::new(),
            item_id: None,
            status: UnitStatus::New,
        };
        augmented.estimated_army_value += unit_value(&unit, patch);
        augmented.units.push(unit);
        let delta = probability(&augmented) - before;
        delta.is_finite().then_some(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked() -> MatchSnapshot {
        tb_grbr::parse_replay(
            include_bytes!("../../../../fixtures/replays/ranked-2379.grbr"),
            "ranked-2379.grbr",
            Some(PatchData::bundled()),
        )
        .unwrap()
    }

    #[test]
    fn predicts_complementary_probabilities_in_every_round() {
        let snapshot = ranked();
        let (fitted, _) = SurrogateModel::fit(&[&snapshot]);
        for model in [SurrogateModel::prior(), fitted] {
            let a = model.predict_match_curve(&snapshot, 0);
            let b = model.predict_match_curve(&snapshot, 1);
            assert_eq!(a.len(), snapshot.rounds.len());
            assert_eq!(a.len(), b.len());
            for ((round_a, p), (round_b, q)) in a.into_iter().zip(b) {
                assert_eq!(round_a, round_b);
                assert!((p + q - 1.0).abs() < 1e-12);
            }
            assert!(model.predict_round(&snapshot, 0, 2).is_none());
        }
    }

    #[test]
    fn more_hp_or_army_value_improves_prior_and_fitted_probabilities() {
        let snapshot = ranked();
        let (fitted, _) = SurrogateModel::fit(&[&snapshot]);
        for model in [SurrogateModel::prior(), fitted] {
            let mut modified = snapshot.clone();
            let id = &snapshot.meta.players[0].id;
            let before = model.predict_round(&modified, 0, 0).unwrap().win_prob;
            let own = modified.rounds[0].players.get_mut(id).unwrap();
            *own.reactor_hp.as_mut().unwrap() += 1000;
            let more_hp = model.predict_round(&modified, 0, 0).unwrap().win_prob;
            assert!(more_hp > before);
            modified.rounds[0]
                .players
                .get_mut(id)
                .unwrap()
                .estimated_army_value += 500.0;
            assert!(model.predict_round(&modified, 0, 0).unwrap().win_prob > more_hp);
        }
    }

    #[test]
    fn fitting_ranked_replay_is_deterministic_and_reports_training_metrics() {
        let snapshot = ranked();
        let (model, eval) = SurrogateModel::fit(&[&snapshot]);
        assert_eq!(
            (model.clone(), eval.clone()),
            SurrogateModel::fit(&[&snapshot])
        );
        assert_ne!(model, SurrogateModel::prior());
        assert_eq!(eval.n_matches, 1);
        assert_eq!(eval.n_rounds, snapshot.rounds.len());
        let target =
            f64::from(snapshot.meta.result.winner_player_ids[0] == snapshot.meta.players[0].id);
        let curve = model.predict_match_curve(&snapshot, 0);
        let brier =
            curve.iter().map(|(_, p)| (p - target).powi(2)).sum::<f64>() / curve.len() as f64;
        assert!((eval.brier_score.unwrap() - brier).abs() < 1e-12);
        assert!((0.0..=1.0).contains(&eval.accuracy.unwrap()));
        assert_eq!(
            model.predict_round(&snapshot, 0, 0).unwrap().drivers.len(),
            3
        );
    }

    #[test]
    fn no_eligible_matches_uses_prior_without_metrics() {
        let mut snapshot = ranked();
        snapshot.meta.result.settled = false;
        let (model, eval) = SurrogateModel::fit(&[&snapshot]);
        assert_eq!(model, SurrogateModel::prior());
        assert_eq!((eval.n_matches, eval.n_rounds), (0, 0));
        assert_eq!((eval.brier_score, eval.accuracy), (None, None));
    }

    #[test]
    fn what_if_matches_prediction_after_adding_a_squad() {
        let mut snapshot = ranked();
        let patch = PatchData::bundled();
        let model = SurrogateModel::prior();
        let id = snapshot.meta.players[0].id.clone();
        let own = &snapshot.rounds[0].players[&id];
        let mut squad = own
            .units
            .iter()
            .find(|u| patch.unit(&u.unit_id).is_some())
            .unwrap()
            .clone();
        let before = model.predict_round(&snapshot, 0, 0).unwrap().win_prob;
        let delta = model
            .what_if_add_unit(&snapshot, 0, 0, &squad.unit_id, patch)
            .unwrap();
        assert!(delta > 0.0);
        assert!(
            model
                .what_if_add_unit(&snapshot, 0, 0, "unknown", patch)
                .is_none()
        );
        assert!(
            model
                .what_if_add_unit(&snapshot, usize::MAX, 0, &squad.unit_id, patch)
                .is_none()
        );
        squad.level = 1;
        squad.tech_ids.clear();
        let own = snapshot.rounds[0].players.get_mut(&id).unwrap();
        own.estimated_army_value += patch.unit(&squad.unit_id).unwrap().cost;
        own.units.push(squad);
        let after = model.predict_round(&snapshot, 0, 0).unwrap().win_prob;
        assert!((after - before - delta).abs() < 1e-12);
    }
}
