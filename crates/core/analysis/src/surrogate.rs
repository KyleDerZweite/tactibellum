//! Local 1v1 match-win estimates from pre-fight deployment state.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use tb_domain::{BoardUnit, MatchSnapshot, PatchData, PlayerRoundState, RoundSnapshot, UnitStatus};

use crate::CompositionRole;
use crate::metrics::{composition, effective_roles, unit_value};

const FEATURE_COUNT: usize = 12;
const SCHEMA_VERSION: u32 = 1;
const LABELS: [&str; FEATURE_COUNT] = [
    "Reactor HP",
    "Army value",
    "Squad count",
    "Researched techs",
    "Total unit levels",
    "Unanswered air",
    "Chaff share",
    "Late-round reactor HP",
    "Splash against chaff",
    "Giant and Titan squads",
    "Anti-air value",
    "Late-round army value",
];
const SEED: [f64; FEATURE_COUNT] = [
    1.5, 0.8, 0.15, 0.2, 0.15, 0.4, 0.2, 0.75, 0.0, 0.0, 0.0, 0.0,
];
type Predictors = [f64; FEATURE_COUNT];
type Sample = (Predictors, f64);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoundFeatures {
    pub hp_diff: f64,
    pub army_value_diff: f64,
    pub squad_count_diff: f64,
    pub tech_count_diff: f64,
    pub level_sum_diff: f64,
    pub air_unanswered_diff: f64,
    pub splash_vs_chaff_diff: f64,
    pub heavy_unit_diff: f64,
    pub anti_air_value_diff: f64,
    pub hp_diff_late: f64,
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
                .collect::<BTreeSet<_>>()
                .len() as f64
        };
        let level_sum =
            |state: &PlayerRoundState| state.units.iter().map(|u| f64::from(u.level)).sum::<f64>();
        let heavy_count = |state: &PlayerRoundState| {
            state
                .units
                .iter()
                .filter(|unit| {
                    let roles = effective_roles(unit, patch);
                    roles.contains("giant") || roles.contains("titan")
                })
                .count() as f64
        };
        let hp_diff = own
            .reactor_hp
            .zip(opponent.reactor_hp)
            .map_or(0.0, |(a, b)| (a as f64 - b as f64) / 3000.0);
        let round_progress = f64::from(round) / 10.0;
        Self {
            hp_diff,
            hp_diff_late: hp_diff * round_progress,
            army_value_diff: (own.estimated_army_value - opponent.estimated_army_value) / 2000.0,
            squad_count_diff: (own.units.len() as f64 - opponent.units.len() as f64) / 10.0,
            tech_count_diff: (tech_count(own) - tech_count(opponent)) / 6.0,
            level_sum_diff: (level_sum(own) - level_sum(opponent)) / 12.0,
            air_unanswered_diff: uncovered_air(
                own_board.values[&CompositionRole::Air],
                opp_board.values[&CompositionRole::AntiAir],
            ) - uncovered_air(
                opp_board.values[&CompositionRole::Air],
                own_board.values[&CompositionRole::AntiAir],
            ),
            chaff_ratio_diff: own_board.metrics.shares[&CompositionRole::Chaff]
                - opp_board.metrics.shares[&CompositionRole::Chaff],
            splash_vs_chaff_diff: (own_board.values[&CompositionRole::ChaffClear]
                * opp_board.metrics.shares[&CompositionRole::Chaff]
                - opp_board.values[&CompositionRole::ChaffClear]
                    * own_board.metrics.shares[&CompositionRole::Chaff])
                / 2000.0,
            heavy_unit_diff: (heavy_count(own) - heavy_count(opponent)) / 4.0,
            anti_air_value_diff: (own_board.values[&CompositionRole::AntiAir]
                - opp_board.values[&CompositionRole::AntiAir])
                / 2000.0,
            round_progress,
        }
    }

    fn predictors(self) -> Predictors {
        // Progress is shared by both players. Interacting it with HP preserves
        // complementary probabilities while letting late HP leads matter more.
        [
            self.hp_diff,
            self.army_value_diff,
            self.squad_count_diff,
            self.tech_count_diff,
            self.level_sum_diff,
            self.air_unanswered_diff,
            self.chaff_ratio_diff,
            self.hp_diff_late,
            self.splash_vs_chaff_diff,
            self.heavy_unit_diff,
            self.anti_air_value_diff,
            self.round_progress * self.army_value_diff,
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurrogateCheckpoint {
    pub schema_version: u32,
    pub catalog_version: String,
    pub weights: [f64; FEATURE_COUNT],
    /// Fixed at zero so swapping players complements the prediction.
    pub bias: f64,
    pub trained_matches: usize,
    pub trained_rounds: usize,
    pub cv_accuracy: Option<f64>,
    pub cv_brier: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "SurrogateCheckpoint", into = "SurrogateCheckpoint")]
pub struct SurrogateModel(SurrogateCheckpoint);

impl From<SurrogateModel> for SurrogateCheckpoint {
    fn from(model: SurrogateModel) -> Self {
        model.0
    }
}

impl TryFrom<SurrogateCheckpoint> for SurrogateModel {
    type Error = &'static str;

    fn try_from(checkpoint: SurrogateCheckpoint) -> Result<Self, Self::Error> {
        if checkpoint.schema_version != SCHEMA_VERSION {
            return Err("unsupported surrogate schema version");
        }
        if checkpoint.catalog_version != PatchData::bundled().version {
            return Err("surrogate catalog version does not match the bundled catalog");
        }
        if checkpoint.bias != 0.0 || !checkpoint.weights.iter().all(|w| w.is_finite()) {
            return Err("surrogate requires finite weights and zero bias");
        }
        Ok(Self(checkpoint))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SurrogateEval {
    pub n_matches: usize,
    pub n_rounds: usize,
    /// Per-round metrics. None when no rounds were evaluated.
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

fn training_matches(snapshots: &[&MatchSnapshot]) -> Vec<Vec<Sample>> {
    let mut matches = Vec::new();
    let mut matches_by_id = BTreeMap::<_, Vec<usize>>::new();
    for snapshot in snapshots {
        let result = &snapshot.meta.result;
        if !result.settled {
            continue;
        }
        let [winner] = result.winner_player_ids.as_slice() else {
            continue;
        };
        let Some(winner_index) = snapshot.meta.players.iter().position(|p| p.id == *winner) else {
            continue;
        };
        let target = f64::from(winner_index == 0);
        let samples = (0..snapshot.rounds.len())
            .filter_map(|index| {
                Some((
                    SurrogateModel::round_predictors(snapshot, index, 0)?,
                    target,
                ))
            })
            .collect::<Vec<_>>();
        if samples.is_empty() {
            continue;
        }
        // Anonymized exports can reuse a battle ID for distinct matches.
        let same_id = matches_by_id
            .entry(snapshot.meta.battle_id.as_deref())
            .or_default();
        if same_id.iter().any(|&index| matches[index] == samples) {
            continue;
        }
        same_id.push(matches.len());
        matches.push(samples);
    }
    matches
}

#[derive(Default)]
struct Scores {
    rounds: usize,
    brier: f64,
    correct: f64,
}

impl Scores {
    fn add(&mut self, model: &SurrogateModel, samples: &[Sample]) {
        for &(x, target) in samples {
            let p = sigmoid(model.score(x));
            self.rounds += 1;
            self.brier += (p - target).powi(2);
            self.correct += if p == 0.5 {
                0.5
            } else {
                f64::from((p > 0.5) == (target == 1.0))
            };
        }
    }

    fn evaluate(&self, n_matches: usize) -> SurrogateEval {
        let n = self.rounds as f64;
        SurrogateEval {
            n_matches,
            n_rounds: self.rounds,
            brier_score: (self.rounds > 0).then(|| self.brier / n),
            accuracy: (self.rounds > 0).then(|| self.correct / n),
        }
    }
}

impl SurrogateModel {
    fn seed() -> Self {
        Self(SurrogateCheckpoint {
            schema_version: SCHEMA_VERSION,
            catalog_version: PatchData::bundled().version.clone(),
            weights: SEED,
            bias: 0.0,
            trained_matches: 0,
            trained_rounds: 0,
            cv_accuracy: None,
            cv_brier: None,
        })
    }

    /// Trained on draw-final-2379 and draws-2379. The ranked fixture is held out.
    pub fn baseline() -> Self {
        static BASELINE: OnceLock<SurrogateModel> = OnceLock::new();
        BASELINE
            .get_or_init(|| {
                serde_json::from_str(include_str!(
                    "../../../../data/models/surrogate-baseline.json"
                ))
                .expect("bundled surrogate checkpoint must match the model and catalog")
            })
            .clone()
    }

    pub fn checkpoint(&self) -> &SurrogateCheckpoint {
        &self.0
    }

    pub fn feature_weights(&self) -> impl Iterator<Item = (&'static str, f64)> + '_ {
        LABELS.into_iter().zip(self.0.weights)
    }

    /// Fine-tune the bundled weights on decided 1v1 matches.
    /// The returned evaluation describes the training set.
    pub fn fit(snapshots: &[&MatchSnapshot]) -> (Self, SurrogateEval) {
        let matches = training_matches(snapshots);
        let mut model = Self::baseline().fit_matches(matches.iter().map(Vec::as_slice));
        if !matches.is_empty() {
            model.record_cv(Self::cross_validate(&matches));
        }
        let eval = model.evaluate(&matches);
        (model, eval)
    }

    /// Train a replacement baseline from fixed seed weights.
    pub fn train_baseline(snapshots: &[&MatchSnapshot]) -> Self {
        let matches = training_matches(snapshots);
        let mut model = Self::seed().fit_matches(matches.iter().map(Vec::as_slice));
        model.record_cv(Self::cross_validate(&matches));
        model
    }

    /// Evaluate pretraining on held-out matches using up to five folds.
    /// Each fold starts from the fixed seed, since bundled weights may
    /// already have seen a replay in the evaluation corpus.
    pub fn evaluate_cv(snapshots: &[&MatchSnapshot]) -> SurrogateEval {
        Self::cross_validate(&training_matches(snapshots))
    }

    fn cross_validate(matches: &[Vec<Sample>]) -> SurrogateEval {
        let folds = matches.len().min(5);
        let mut scores = Scores::default();
        if folds < 2 {
            return scores.evaluate(0);
        }
        for fold in 0..folds {
            let training = matches
                .iter()
                .enumerate()
                .filter(|(index, _)| index % folds != fold)
                .map(|(_, samples)| samples.as_slice());
            let model = Self::seed().fit_matches(training);
            for samples in matches.iter().skip(fold).step_by(folds) {
                scores.add(&model, samples);
            }
        }
        scores.evaluate(matches.len())
    }

    fn record_cv(&mut self, eval: SurrogateEval) {
        self.0.cv_accuracy = eval.accuracy;
        self.0.cv_brier = eval.brier_score;
    }

    fn evaluate(&self, matches: &[Vec<Sample>]) -> SurrogateEval {
        let mut scores = Scores::default();
        for samples in matches {
            scores.add(self, samples);
        }
        scores.evaluate(matches.len())
    }

    fn fit_matches<'a>(&self, matches: impl Iterator<Item = &'a [Sample]>) -> Self {
        let mut samples = Vec::new();
        let mut n_matches = 0;
        for rounds in matches {
            n_matches += 1;
            samples.extend_from_slice(rounds);
        }
        let mut model = self.clone();
        if samples.is_empty() {
            return model;
        }
        model.0.trained_matches = n_matches;
        model.0.trained_rounds = samples.len();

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
            let mut gradient = [0.0; FEATURE_COUNT];
            for (x, target) in &samples {
                let error = sigmoid(model.score(*x)) - target;
                for (g, value) in gradient.iter_mut().zip(x) {
                    *g += error * value;
                }
            }
            for (i, weight) in model.0.weights.iter_mut().enumerate() {
                *weight -= step * (gradient[i] / n + penalty * (*weight - self.0.weights[i]));
            }
            // Project the HP and army coefficients to maintain monotonicity.
            for i in [0, 1, 7, 11] {
                model.0.weights[i] = model.0.weights[i].max(0.01);
            }
        }

        model
    }

    fn score(&self, x: Predictors) -> f64 {
        self.0.weights.iter().zip(x).map(|(w, v)| w * v).sum()
    }

    fn round_predictors(
        snapshot: &MatchSnapshot,
        round_index: usize,
        own_player_idx: usize,
    ) -> Option<Predictors> {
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
            .zip(self.0.weights.iter().zip(x).map(|(w, v)| w * v))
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
    fn bundled_checkpoint_round_trips_and_scores_held_out_ranked_replay() {
        let model = SurrogateModel::baseline();
        let checkpoint = model.checkpoint();
        assert_eq!(checkpoint.catalog_version, PatchData::bundled().version);
        assert!(checkpoint.trained_matches >= 2);
        assert!(checkpoint.cv_brier.is_some());
        let json = serde_json::to_string(&model).unwrap();
        let restored: SurrogateModel = serde_json::from_str(&json).unwrap();
        for ((_, actual), (_, expected)) in restored.feature_weights().zip(model.feature_weights())
        {
            assert!((actual - expected).abs() < 1e-12);
        }

        let snapshot = ranked();
        let matches = training_matches(&[&snapshot]);
        let baseline = model.evaluate(&matches).brier_score.unwrap();
        assert!(
            baseline.is_finite() && baseline < 0.30,
            "bundled Brier {baseline} out of range"
        );
        assert!(
            checkpoint.cv_brier.is_some_and(|b| b < 0.25),
            "bundled CV Brier should beat coin-flip (0.25)"
        );
    }

    #[test]
    fn cross_validation_counts_distinct_matches_and_requires_two() {
        let first = ranked();
        let second = tb_grbr::parse_replay(
            include_bytes!("../../../../fixtures/replays/draw-final-2379.grbr"),
            "draw-final-2379.grbr",
            Some(PatchData::bundled()),
        )
        .unwrap();
        let single = SurrogateModel::evaluate_cv(&[&first, &first]);
        assert_eq!((single.accuracy, single.brier_score), (None, None));
        let eval = SurrogateModel::evaluate_cv(&[&first, &second, &first]);
        assert_eq!(eval.n_matches, 2);
        assert_eq!(eval.n_rounds, first.rounds.len() + second.rounds.len());
        assert!(eval.accuracy.is_some());
        let squared_errors = [(&first, &second), (&second, &first)]
            .into_iter()
            .map(|(training, held_out)| {
                let model = SurrogateModel::train_baseline(&[training]);
                let target = f64::from(
                    held_out.meta.result.winner_player_ids[0] == held_out.meta.players[0].id,
                );
                model
                    .predict_match_curve(held_out, 0)
                    .iter()
                    .map(|(_, p)| (p - target).powi(2))
                    .sum::<f64>()
            })
            .sum::<f64>();
        assert!((eval.brier_score.unwrap() - squared_errors / eval.n_rounds as f64).abs() < 1e-12);
    }

    #[test]
    fn predicts_complementary_probabilities_in_every_round() {
        let snapshot = ranked();
        let (fitted, _) = SurrogateModel::fit(&[&snapshot]);
        for model in [SurrogateModel::baseline(), fitted] {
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
    fn more_hp_or_army_value_improves_baseline_and_fitted_probabilities() {
        let snapshot = ranked();
        let (fitted, _) = SurrogateModel::fit(&[&snapshot]);
        for model in [SurrogateModel::baseline(), fitted] {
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
        assert_ne!(model, SurrogateModel::baseline());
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
    fn no_eligible_matches_uses_baseline_without_metrics() {
        let mut snapshot = ranked();
        snapshot.meta.result.settled = false;
        let (model, eval) = SurrogateModel::fit(&[&snapshot]);
        assert_eq!(model, SurrogateModel::baseline());
        assert_eq!((eval.n_matches, eval.n_rounds), (0, 0));
        assert_eq!((eval.brier_score, eval.accuracy), (None, None));
    }

    #[test]
    fn what_if_matches_prediction_after_adding_a_squad() {
        let mut snapshot = ranked();
        let patch = PatchData::bundled();
        let model = SurrogateModel::baseline();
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
