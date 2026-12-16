//! Local 1v1 round-win estimates from pre-fight deployment state.
//!
//! Each decided round is labelled with that round's fight result. Board statistics are
//! combined with the outcome of the coarse fight simulator in [`crate::sim`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use tb_domain::{BoardUnit, MatchSnapshot, PatchData, PlayerRoundState, RoundSnapshot, UnitStatus};

use tb_domain::catalog::UnitReferenceData;
use tb_domain::{FightResult, PlayerRoundOutcome};

use crate::CompositionRole;
use crate::metrics::{composition, effective_roles, unit_value};
use crate::sim::{SimConfig, simulate_round};

const FEATURE_COUNT: usize = 14;
const SCHEMA_VERSION: u32 = 2;
const CALIBRATION_BINS: usize = 10;
const MIN_CALIBRATION_SCALE: f64 = 0.1;
const MAX_CALIBRATION_SCALE: f64 = 10.0;
const CALIBRATION_PENALTY: f64 = 0.01;

fn default_calibration_temperature() -> f64 {
    1.0
}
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
    "Simulated surviving value",
    "Simulated fight winner",
];
const SEED: [f64; FEATURE_COUNT] = [
    0.0, 0.8, 0.15, 0.2, 0.15, 0.4, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.3,
];
/// Coefficients projected to stay positive so more army or a better simulated fight never hurts.
const MONOTONE: [usize; 3] = [1, 11, 12];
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
    /// Simulated surviving army value lead, per 2000, clamped to `[-3, 3]`.
    pub sim_value_diff: f64,
    /// Simulated fight winner: `1` own, `-1` opponent, `0` draw, averaged over both side orders.
    pub sim_winner_sign: f64,
}

/// Simulator features for `own` against `opponent`, anti-symmetric in the two players.
/// The fight is run with each player on side 0 and the two results are averaged.
fn sim_features(
    round: &RoundSnapshot,
    own_id: &str,
    opponent_id: &str,
    patch: &PatchData,
) -> (f64, f64) {
    simulate_both_orders(round, own_id, opponent_id, patch).1
}

fn simulate_both_orders(
    round: &RoundSnapshot,
    own_id: &str,
    opponent_id: &str,
    patch: &PatchData,
) -> (crate::SimOutcome, (f64, f64)) {
    let refs = UnitReferenceData::bundled();
    let features = |outcome: &crate::SimOutcome| {
        let value =
            ((outcome.p0_remaining_value - outcome.p1_remaining_value) / 2000.0).clamp(-3.0, 3.0);
        let sign = match outcome.winner {
            Some(0) => 1.0,
            Some(_) => -1.0,
            None => 0.0,
        };
        (value, sign)
    };
    let simulate = |a, b| simulate_round(round, a, b, patch, refs, SimConfig::default());
    let outcome = simulate(own_id, opponent_id);
    let (value_ab, sign_ab) = features(&outcome);
    let (value_ba, sign_ba) = features(&simulate(opponent_id, own_id));
    let (value, sign) = ((value_ab - value_ba) / 2.0, (sign_ab - sign_ba) / 2.0);
    (outcome, (if value.is_finite() { value } else { 0.0 }, sign))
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
            sim_features(round, own_id, opponent_id, patch),
        ))
    }

    fn from_states(
        round: u32,
        own: &PlayerRoundState,
        opponent: &PlayerRoundState,
        patch: &PatchData,
        (sim_value_diff, sim_winner_sign): (f64, f64),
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
            sim_value_diff,
            sim_winner_sign,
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
            self.sim_value_diff,
            self.sim_winner_sign,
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
    /// Positive temperature divisor on log-odds, fit on battle-held-out logits.
    #[serde(default = "default_calibration_temperature")]
    pub calibration_temperature: f64,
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
        if !checkpoint.calibration_temperature.is_finite()
            || checkpoint.calibration_temperature <= 0.0
        {
            return Err("surrogate requires a finite positive calibration temperature");
        }
        Ok(Self(checkpoint))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationBin {
    pub lower: f64,
    pub upper: f64,
    pub count: usize,
    pub mean_predicted: f64,
    pub empirical_win_rate: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SurrogateEval {
    pub n_matches: usize,
    pub n_rounds: usize,
    /// Per-round metrics. None when no rounds were evaluated.
    pub brier_score: Option<f64>,
    pub accuracy: Option<f64>,
    /// Non-empty reliability bins over predicted win probability in `[0, 1]`.
    #[serde(default)]
    pub calibration_bins: Vec<CalibrationBin>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoundPrediction {
    pub win_prob: f64,
    /// The largest signed contributions to log-odds, ranked by absolute magnitude.
    pub drivers: Vec<(String, f64)>,
}

struct RoundStates<'a> {
    round: &'a RoundSnapshot,
    own_id: &'a str,
    opponent_id: &'a str,
    own: &'a PlayerRoundState,
    opponent: &'a PlayerRoundState,
}

fn round_states(
    snapshot: &MatchSnapshot,
    round_index: usize,
    own_player_idx: usize,
) -> Option<RoundStates<'_>> {
    if !snapshot.is_one_vs_one() || own_player_idx >= 2 {
        return None;
    }
    let round = snapshot.rounds.get(round_index)?;
    let own_id = snapshot.meta.players[own_player_idx].id.as_str();
    let opponent_id = snapshot.meta.players[1 - own_player_idx].id.as_str();
    Some(RoundStates {
        round,
        own_id,
        opponent_id,
        own: round.players.get(own_id)?,
        opponent: round.players.get(opponent_id)?,
    })
}

/// `1` when player 0 won this round's fight, `0` when player 1 won, `None` otherwise.
/// A mutual wipe reads `Win` for both players and is skipped like a draw.
fn round_target(snapshot: &MatchSnapshot, round: &RoundSnapshot) -> Option<f64> {
    let outcome = round.outcome.as_ref()?;
    let result = |index: usize| {
        let id = &snapshot.meta.players[index].id;
        outcome
            .players
            .iter()
            .find(|p: &&PlayerRoundOutcome| p.player_id == *id)?
            .result
    };
    match (result(0)?, result(1)?) {
        (FightResult::Win, FightResult::Lose) => Some(1.0),
        (FightResult::Lose, FightResult::Win) => Some(0.0),
        _ => None,
    }
}

fn sigmoid(score: f64) -> f64 {
    1.0 / (1.0 + (-score).exp())
}

fn training_matches(snapshots: &[&MatchSnapshot]) -> Vec<Vec<Sample>> {
    let mut matches = Vec::new();
    let mut matches_by_id = BTreeMap::<_, Vec<usize>>::new();
    for snapshot in snapshots {
        if snapshot.is_historical_2340() || !snapshot.is_one_vs_one() {
            continue;
        }
        let samples = (0..snapshot.rounds.len())
            .filter_map(|index| {
                let target = round_target(snapshot, &snapshot.rounds[index])?;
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

/// Anti-symmetric log-odds: `score(-x) == -score(x)` keeps swapped players complementary.
trait Scorer {
    fn score(&self, x: Predictors) -> f64;
}

#[derive(Default)]
struct Scores {
    rounds: usize,
    brier: f64,
    log_loss: f64,
    correct: f64,
    bins: [(usize, f64, f64); CALIBRATION_BINS],
}

impl Scores {
    fn add(&mut self, model: &impl Scorer, samples: &[Sample]) {
        for &(x, target) in samples {
            let p = sigmoid(model.score(x));
            self.rounds += 1;
            self.brier += (p - target).powi(2);
            let q = p.clamp(1e-12, 1.0 - 1e-12);
            self.log_loss -= target * q.ln() + (1.0 - target) * (1.0 - q).ln();
            self.correct += if p == 0.5 {
                0.5
            } else {
                f64::from((p > 0.5) == (target == 1.0))
            };
            let bin = ((p * CALIBRATION_BINS as f64).floor() as usize).min(CALIBRATION_BINS - 1);
            self.bins[bin].0 += 1;
            self.bins[bin].1 += p;
            self.bins[bin].2 += target;
        }
    }

    fn evaluate(&self, n_matches: usize) -> SurrogateEval {
        let n = self.rounds as f64;
        let calibration_bins = self
            .bins
            .iter()
            .enumerate()
            .filter(|(_, bin)| bin.0 > 0)
            .map(|(idx, &(count, sum_p, sum_y))| CalibrationBin {
                lower: idx as f64 / CALIBRATION_BINS as f64,
                upper: (idx + 1) as f64 / CALIBRATION_BINS as f64,
                count,
                mean_predicted: sum_p / count as f64,
                empirical_win_rate: sum_y / count as f64,
            })
            .collect();
        SurrogateEval {
            n_matches,
            n_rounds: self.rounds,
            brier_score: (self.rounds > 0).then(|| self.brier / n),
            accuracy: (self.rounds > 0).then(|| self.correct / n),
            calibration_bins,
        }
    }
}

/// Fit a positive temperature `T` on battle-held-out `(raw_logit, target)` pairs
/// by minimizing regularized logistic loss with respect to `scale = 1 / T`.
fn fit_temperature(pairs: &[(f64, f64)]) -> f64 {
    if pairs.is_empty() || pairs.iter().map(|(s, _)| s * s).sum::<f64>().abs() < 1e-12 {
        return 1.0;
    }
    let n = pairs.len() as f64;
    let mut scale = 1.0_f64;
    for _ in 0..30 {
        let mut grad = 0.0;
        let mut hess = 0.0;
        for &(s, y) in pairs {
            let p = sigmoid(scale * s);
            grad += (p - y) * s;
            hess += p * (1.0 - p) * s * s;
        }
        grad = grad / n + CALIBRATION_PENALTY * (scale - 1.0);
        hess = hess / n + CALIBRATION_PENALTY;
        let next = (scale - grad / hess).clamp(MIN_CALIBRATION_SCALE, MAX_CALIBRATION_SCALE);
        if (next - scale).abs() < 1e-12 {
            scale = next;
            break;
        }
        scale = next;
    }
    1.0 / scale
}

impl Scorer for SurrogateModel {
    fn score(&self, x: Predictors) -> f64 {
        self.raw_score(x) / self.0.calibration_temperature
    }
}

impl SurrogateModel {
    fn raw_score(&self, x: Predictors) -> f64 {
        self.0.weights.iter().zip(x).map(|(w, v)| w * v).sum()
    }

    fn seed() -> Self {
        Self(SurrogateCheckpoint {
            schema_version: SCHEMA_VERSION,
            catalog_version: PatchData::bundled().version.clone(),
            weights: SEED,
            bias: 0.0,
            calibration_temperature: 1.0,
            trained_matches: 0,
            trained_rounds: 0,
            cv_accuracy: None,
            cv_brier: None,
        })
    }

    /// Trained on build-compatible local 1v1 replays.
    pub fn baseline() -> Self {
        static BASELINE: OnceLock<SurrogateModel> = OnceLock::new();
        BASELINE
            .get_or_init(|| {
                serde_json::from_str(include_str!("../../../../models/surrogate/v1/model.json"))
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
        let slices = matches.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let mut model = Self::baseline().fit_calibrated(&slices);
        if !matches.is_empty() {
            model.record_cv(Self::cross_validate(&matches));
        }
        let eval = model.evaluate(&matches);
        (model, eval)
    }

    /// Train a replacement baseline from fixed seed weights.
    pub fn train_baseline(snapshots: &[&MatchSnapshot]) -> Self {
        let matches = training_matches(snapshots);
        let slices = matches.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let mut model = Self::seed().fit_calibrated(&slices);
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
                .map(|(_, samples)| samples.as_slice())
                .collect::<Vec<_>>();
            let model = Self::seed().fit_calibrated(&training);
            for samples in matches.iter().skip(fold).step_by(folds) {
                scores.add(&model, samples);
            }
        }
        scores.evaluate(matches.len())
    }

    fn fit_calibrated(&self, matches: &[&[Sample]]) -> Self {
        let mut model = self.fit_matches(matches.iter().copied());
        let folds = matches.len().min(5);
        if folds < 2 {
            return model;
        }
        let mut oof = Vec::new();
        for fold in 0..folds {
            let training = matches
                .iter()
                .enumerate()
                .filter(|(index, _)| index % folds != fold)
                .map(|(_, samples)| *samples);
            let fold_model = self.fit_matches(training);
            for samples in matches.iter().skip(fold).step_by(folds) {
                for &(x, target) in *samples {
                    oof.push((fold_model.raw_score(x), target));
                }
            }
        }
        model.0.calibration_temperature = fit_temperature(&oof);
        model
    }

    fn record_cv(&mut self, eval: SurrogateEval) {
        self.0.cv_accuracy = eval.accuracy;
        self.0.cv_brier = eval.brier_score;
    }

    /// Score a fixed checkpoint on exactly the same eligible rounds used for CV.
    pub fn evaluate_snapshots(&self, snapshots: &[&MatchSnapshot]) -> SurrogateEval {
        self.evaluate(&training_matches(snapshots))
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
        model.0.calibration_temperature = 1.0;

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
            for i in MONOTONE {
                model.0.weights[i] = model.0.weights[i].max(0.01);
            }
        }

        model
    }

    fn round_predictors(
        snapshot: &MatchSnapshot,
        round_index: usize,
        own_player_idx: usize,
    ) -> Option<Predictors> {
        let s = round_states(snapshot, round_index, own_player_idx)?;
        let patch = PatchData::bundled();
        let x = RoundFeatures::from_states(
            s.round.round_number,
            s.own,
            s.opponent,
            patch,
            sim_features(s.round, s.own_id, s.opponent_id, patch),
        )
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
            .zip(
                self.0
                    .weights
                    .iter()
                    .zip(x)
                    .map(|(w, v)| (w * v) / self.0.calibration_temperature),
            )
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

    /// Evaluate a synthetic round and return the own-side simulation used by the model.
    pub fn predict_round_win(
        &self,
        round: &RoundSnapshot,
        own_id: &str,
        opponent_id: &str,
        patch: &PatchData,
    ) -> Option<(f64, crate::SimOutcome)> {
        let own = round.players.get(own_id)?;
        let opponent = round.players.get(opponent_id)?;
        let (outcome, simulation) = simulate_both_orders(round, own_id, opponent_id, patch);
        let x = RoundFeatures::from_states(round.round_number, own, opponent, patch, simulation)
            .predictors();
        let prob = sigmoid(self.score(x));
        prob.is_finite()
            .then_some((prob.clamp(f64::EPSILON, 1.0 - f64::EPSILON), outcome))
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
        let s = round_states(snapshot, round_index, own_player_idx)?;
        let probability = |state: &PlayerRoundState| {
            let mut round = s.round.clone();
            round.players.insert(s.own_id.to_owned(), state.clone());
            let sim = sim_features(&round, s.own_id, s.opponent_id, patch);
            sigmoid(
                self.score(
                    RoundFeatures::from_states(round.round_number, state, s.opponent, patch, sim)
                        .predictors(),
                ),
            )
        };
        let before = probability(s.own);
        let mut augmented = s.own.clone();
        let (x, y) = slot_position(s.own, patch, unit_id);
        let unit = BoardUnit {
            item_ids: vec![],
            sell_supply: None,
            instance_id: String::new(),
            unit_id: unit_id.to_owned(),
            level: 1,
            x,
            y,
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

    /// Win-probability change from adding one tech to a deployed squad of `unit_id`.
    pub fn what_if_tech(
        &self,
        snapshot: &MatchSnapshot,
        round_index: usize,
        own_player_idx: usize,
        unit_id: &str,
        tech_id: &str,
    ) -> Option<f64> {
        let patch = PatchData::bundled();
        patch.unit(unit_id)?;
        patch.tech(unit_id, tech_id)?;
        let s = round_states(snapshot, round_index, own_player_idx)?;
        let probability = |state: &PlayerRoundState| {
            let mut round = s.round.clone();
            round.players.insert(s.own_id.to_owned(), state.clone());
            let sim = sim_features(&round, s.own_id, s.opponent_id, patch);
            sigmoid(
                self.score(
                    RoundFeatures::from_states(round.round_number, state, s.opponent, patch, sim)
                        .predictors(),
                ),
            )
        };
        let before = probability(s.own);
        let mut augmented = s.own.clone();
        // A bought tech applies to every squad of the unit.
        let mut applied = false;
        for squad in augmented.units.iter_mut().filter(|unit| {
            unit.unit_id == unit_id && !unit.tech_ids.iter().any(|owned| owned == tech_id)
        }) {
            squad.tech_ids.push(tech_id.to_owned());
            applied = true;
        }
        if !applied {
            return None;
        }
        let delta = probability(&augmented) - before;
        delta.is_finite().then_some(delta)
    }
}

/// Next free default slot for an additional squad, in the owning side's half.
/// Mirrors the live calculator's formation ranks by role/range.
fn slot_position(state: &PlayerRoundState, patch: &PatchData, unit_id: &str) -> (f64, f64) {
    let rank_of = |id: &str| {
        patch.unit(id).map_or(1, |unit| {
            let range = unit.range.unwrap_or_default();
            if unit.has_role("chaff") || range < 60.0 {
                0
            } else if range < 110.0 {
                1
            } else {
                2
            }
        })
    };
    let rank = rank_of(unit_id);
    // Known own positions tell which half is theirs; default to the south half.
    let own_sign = state
        .units
        .iter()
        .filter(|unit| unit.position_known)
        .map(|unit| unit.y.signum())
        .sum::<f64>();
    let direction = if own_sign > 0.0 { 1.0 } else { -1.0 };
    let index = state
        .units
        .iter()
        .filter(|unit| rank_of(&unit.unit_id) == rank)
        .count() as u32;
    let column = index % 17;
    let offset = f64::from(column.div_ceil(2)) * 16.0;
    let x = if column.is_multiple_of(2) {
        -offset
    } else {
        offset
    };
    let y = direction * (35.0 + f64::from(rank * 80) + f64::from(index / 17) * 13.0);
    (x, y)
}

/// Held-out and in-fold metrics for one model family under match-grouped CV.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchmarkRow {
    pub model: &'static str,
    pub n_matches: usize,
    pub n_rounds: usize,
    pub cv_accuracy: f64,
    pub cv_brier: f64,
    pub cv_log_loss: f64,
    /// Mean Brier score on each fold's own training matches.
    pub train_brier: f64,
}

/// Compare the linear, MLP and GBDT surrogates on identical folds.
/// Every round of a match lands in exactly one validation fold.
/// Returns an empty list when fewer than two eligible matches exist.
pub fn benchmark_models(snapshots: &[&MatchSnapshot]) -> Vec<BenchmarkRow> {
    let matches = training_matches(snapshots);
    let folds = matches.len().min(5);
    if folds < 2 {
        return Vec::new();
    }
    type Trainer = fn(&[&[Sample]]) -> Box<dyn Fn(Predictors) -> f64>;
    let trainers: [(&'static str, Trainer); 3] = [
        ("Linear logistic", |m| {
            let model = SurrogateModel::seed().fit_calibrated(m);
            Box::new(move |x| model.score(x))
        }),
        ("MLP 14-8-1", |m| {
            let model = Mlp::train(m);
            Box::new(move |x| model.score(x))
        }),
        ("GBDT depth 2", |m| {
            let model = Gbdt::train(m);
            Box::new(move |x| model.score(x))
        }),
    ];
    trainers
        .into_iter()
        .map(|(name, train)| {
            let mut held_out = Scores::default();
            let mut train_brier = 0.0;
            for fold in 0..folds {
                let (training, validation): (Vec<_>, Vec<_>) = matches
                    .iter()
                    .enumerate()
                    .partition(|(index, _)| index % folds != fold);
                let training = training
                    .iter()
                    .map(|(_, m)| m.as_slice())
                    .collect::<Vec<_>>();
                let score = Closure(train(&training));
                let mut in_fold = Scores::default();
                for samples in &training {
                    in_fold.add(&score, samples);
                }
                train_brier += in_fold.brier / in_fold.rounds as f64;
                for (_, samples) in validation {
                    held_out.add(&score, samples);
                }
            }
            let n = held_out.rounds as f64;
            BenchmarkRow {
                model: name,
                n_matches: matches.len(),
                n_rounds: held_out.rounds,
                cv_accuracy: held_out.correct / n,
                cv_brier: held_out.brier / n,
                cv_log_loss: held_out.log_loss / n,
                train_brier: train_brier / folds as f64,
            }
        })
        .collect()
}

struct Closure(Box<dyn Fn(Predictors) -> f64>);

impl Scorer for Closure {
    fn score(&self, x: Predictors) -> f64 {
        (self.0)(x)
    }
}

fn flatten(matches: &[&[Sample]]) -> Vec<Sample> {
    matches.iter().flat_map(|m| m.iter().copied()).collect()
}

fn negate(x: Predictors) -> Predictors {
    x.map(|v| -v)
}

const HIDDEN: usize = 8;

/// `12 -> 8 (tanh) -> 1` without biases, so the network is an odd function.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mlp {
    hidden: [[f64; FEATURE_COUNT]; HIDDEN],
    output: [f64; HIDDEN],
}

impl Scorer for Mlp {
    fn score(&self, x: Predictors) -> f64 {
        self.hidden
            .iter()
            .zip(self.output)
            .map(|(row, out)| out * dot(row, &x).tanh())
            .sum()
    }
}

fn dot(a: &Predictors, b: &Predictors) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

impl Mlp {
    const EPOCHS: usize = 1500;
    const LEARNING_RATE: f64 = 0.01;
    const WEIGHT_DECAY: f64 = 0.01;

    /// Full-batch Adam from a fixed pseudo-random start.
    fn train(matches: &[&[Sample]]) -> Self {
        let samples = flatten(matches);
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut uniform = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        };
        let mut model = Self {
            hidden: [[0.0; FEATURE_COUNT]; HIDDEN],
            output: [0.0; HIDDEN],
        };
        for row in &mut model.hidden {
            row.iter_mut().for_each(|w| *w = uniform());
        }
        model.output.iter_mut().for_each(|w| *w = uniform());
        if samples.is_empty() {
            return model;
        }
        let n = samples.len() as f64;
        const PARAMS: usize = HIDDEN * (FEATURE_COUNT + 1);
        let (mut m, mut v) = ([0.0; PARAMS], [0.0; PARAMS]);
        for epoch in 1..=Self::EPOCHS {
            let mut grad = [0.0; PARAMS];
            for (x, target) in &samples {
                let activations = model.hidden.map(|row| dot(&row, x).tanh());
                let score: f64 = activations
                    .iter()
                    .zip(model.output)
                    .map(|(a, o)| a * o)
                    .sum();
                let error = (sigmoid(score) - target) / n;
                for j in 0..HIDDEN {
                    grad[HIDDEN * FEATURE_COUNT + j] += error * activations[j];
                    let back = error * model.output[j] * (1.0 - activations[j].powi(2));
                    for (k, value) in x.iter().enumerate() {
                        grad[j * FEATURE_COUNT + k] += back * value;
                    }
                }
            }
            let (b1, b2) = (0.9_f64, 0.999_f64);
            let correction = Self::LEARNING_RATE * (1.0 - b2.powi(epoch as i32)).sqrt()
                / (1.0 - b1.powi(epoch as i32));
            let params = model
                .hidden
                .iter_mut()
                .flat_map(|row| row.iter_mut())
                .chain(model.output.iter_mut());
            for (i, w) in params.enumerate() {
                let g = grad[i] + Self::WEIGHT_DECAY * *w;
                m[i] = b1 * m[i] + (1.0 - b1) * g;
                v[i] = b2 * v[i] + (1.0 - b2) * g * g;
                *w -= correction * m[i] / (v[i].sqrt() + 1e-8);
            }
        }
        model
    }
}

/// Depth-2 tree over nodes `[root, left, right]` and four leaves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Tree {
    feature: [usize; 3],
    threshold: [f64; 3],
    /// Leaf values already scaled by the learning rate.
    leaf: [f64; 4],
}

impl Tree {
    fn leaf_index(&self, x: &Predictors) -> usize {
        let right = |node: usize| usize::from(x[self.feature[node]] > self.threshold[node]);
        let side = right(0);
        2 * side + right(1 + side)
    }
}

/// Gradient-boosted depth-2 trees scored as `0.5 * (raw(x) - raw(-x))`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gbdt {
    trees: Vec<Tree>,
}

impl Scorer for Gbdt {
    fn score(&self, x: Predictors) -> f64 {
        0.5 * (self.raw(&x) - self.raw(&negate(x)))
    }
}

impl Gbdt {
    const TREES: usize = 150;
    const LEARNING_RATE: f64 = 0.05;
    const MIN_LEAF_SAMPLES: usize = 20;
    const LAMBDA: f64 = 1.0;

    fn raw(&self, x: &Predictors) -> f64 {
        self.trees.iter().map(|t| t.leaf[t.leaf_index(x)]).sum()
    }

    /// Newton boosting on the logistic loss over both player perspectives.
    fn train(matches: &[&[Sample]]) -> Self {
        let samples = flatten(matches)
            .into_iter()
            .flat_map(|(x, y)| [(x, y), (negate(x), 1.0 - y)])
            .collect::<Vec<_>>();
        let mut raw = vec![0.0; samples.len()];
        let mut trees = Vec::with_capacity(Self::TREES);
        for _ in 0..Self::TREES {
            let (grad, hess): (Vec<_>, Vec<_>) = samples
                .iter()
                .zip(&raw)
                .map(|((_, y), r)| {
                    let p = sigmoid(*r);
                    (p - y, (p * (1.0 - p)).max(1e-6))
                })
                .unzip();
            let all = (0..samples.len()).collect::<Vec<_>>();
            let no_split = (0, f64::MAX, all.clone(), Vec::new());
            let (f0, t0, left, right) =
                best_split(&samples, &grad, &hess, &all).unwrap_or(no_split);
            let mut tree = Tree {
                feature: [f0, 0, 0],
                threshold: [t0, f64::MAX, f64::MAX],
                leaf: [0.0; 4],
            };
            for (side, indices) in [left, right].into_iter().enumerate() {
                let (f, t, low, high) = best_split(&samples, &grad, &hess, &indices).unwrap_or((
                    0,
                    f64::MAX,
                    indices,
                    Vec::new(),
                ));
                tree.feature[1 + side] = f;
                tree.threshold[1 + side] = t;
                for (child, members) in [low, high].iter().enumerate() {
                    let g: f64 = members.iter().map(|&i| grad[i]).sum();
                    let h: f64 = members.iter().map(|&i| hess[i]).sum();
                    tree.leaf[2 * side + child] = -Self::LEARNING_RATE * g / (h + Self::LAMBDA);
                }
            }
            for ((x, _), r) in samples.iter().zip(&mut raw) {
                *r += tree.leaf[tree.leaf_index(x)];
            }
            trees.push(tree);
        }
        Self { trees }
    }
}

type Split = (usize, f64, Vec<usize>, Vec<usize>);

fn best_split(samples: &[Sample], grad: &[f64], hess: &[f64], indices: &[usize]) -> Option<Split> {
    let gain = |g: f64, h: f64| g * g / (h + Gbdt::LAMBDA);
    let total_g: f64 = indices.iter().map(|&i| grad[i]).sum();
    let total_h: f64 = indices.iter().map(|&i| hess[i]).sum();
    let parent = gain(total_g, total_h);
    let mut best: Option<(f64, usize, f64)> = None;
    let mut sorted = indices.to_vec();
    for feature in 0..FEATURE_COUNT {
        sorted.sort_by(|&a, &b| samples[a].0[feature].total_cmp(&samples[b].0[feature]));
        let (mut g, mut h) = (0.0, 0.0);
        for (count, pair) in sorted.windows(2).enumerate() {
            g += grad[pair[0]];
            h += hess[pair[0]];
            let (low, high) = (samples[pair[0]].0[feature], samples[pair[1]].0[feature]);
            let left = count + 1;
            if low == high
                || left < Gbdt::MIN_LEAF_SAMPLES
                || sorted.len() - left < Gbdt::MIN_LEAF_SAMPLES
            {
                continue;
            }
            let improvement = gain(g, h) + gain(total_g - g, total_h - h) - parent;
            if improvement > 1e-12 && best.is_none_or(|(b, _, _)| improvement > b) {
                best = Some((improvement, feature, 0.5 * (low + high)));
            }
        }
    }
    let (_, feature, threshold) = best?;
    let (left, right) = indices
        .iter()
        .partition(|&&i| samples[i].0[feature] <= threshold);
    Some((feature, threshold, left, right))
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
        assert_eq!(
            eval.n_rounds,
            decided(&first).len() + decided(&second).len()
        );
        assert!(eval.accuracy.is_some());
        let squared_errors = [(&first, &second), (&second, &first)]
            .into_iter()
            .map(|(training, held_out)| {
                let model = SurrogateModel::train_baseline(&[training]);
                decided(held_out)
                    .into_iter()
                    .map(|(index, target)| {
                        let p = model.predict_round(held_out, index, 0).unwrap().win_prob;
                        (p - target).powi(2)
                    })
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
        let rounds = decided(&snapshot);
        assert_eq!(eval.n_rounds, rounds.len());
        let brier = rounds
            .iter()
            .map(|&(index, target)| {
                (model.predict_round(&snapshot, index, 0).unwrap().win_prob - target).powi(2)
            })
            .sum::<f64>()
            / rounds.len() as f64;
        assert!((eval.brier_score.unwrap() - brier).abs() < 1e-12);
        assert!((0.0..=1.0).contains(&eval.accuracy.unwrap()));
        assert_eq!(
            model.predict_round(&snapshot, 0, 0).unwrap().drivers.len(),
            3
        );
    }

    #[test]
    fn historical_matches_stay_out_of_current_training() {
        let mut historical = ranked();
        for version in ["2340", "2.0.0.5.2340"] {
            historical.meta.game_version = Some(version.into());
            assert!(training_matches(&[&historical]).is_empty());
        }
    }

    #[test]
    fn no_eligible_matches_uses_baseline_without_metrics() {
        let mut snapshot = ranked();
        for round in &mut snapshot.rounds {
            round.outcome = None;
        }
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
        assert!(delta.is_finite());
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
        let (slot_x, slot_y) = slot_position(own, patch, &squad.unit_id);
        squad.level = 1;
        squad.tech_ids.clear();
        squad.instance_id.clear();
        (squad.x, squad.y, squad.orientation, squad.position_known) = (slot_x, slot_y, None, false);
        squad.item_id = None;
        squad.status = UnitStatus::New;
        let own = snapshot.rounds[0].players.get_mut(&id).unwrap();
        own.estimated_army_value += patch.unit(&squad.unit_id).unwrap().cost;
        own.units.push(squad);
        let after = model.predict_round(&snapshot, 0, 0).unwrap().win_prob;
        assert!((after - before - delta).abs() < 1e-12);
    }

    #[test]
    fn what_if_tech_matches_prediction_after_adding_the_tech() {
        let snapshot = ranked();
        let patch = PatchData::bundled();
        let model = SurrogateModel::baseline();
        let id = &snapshot.meta.players[0].id;
        let own = &snapshot.rounds[0].players[id];
        let (unit_id, tech_id) = own
            .units
            .iter()
            .find_map(|unit| {
                let def = patch.unit(&unit.unit_id)?;
                let (tech_id, _) = def
                    .techs
                    .iter()
                    .find(|(tech_id, _)| !unit.tech_ids.contains(*tech_id))?;
                Some((unit.unit_id.clone(), tech_id.clone()))
            })
            .expect("a deployed squad with an unpurchased tech");
        let before = model.predict_round(&snapshot, 0, 0).unwrap().win_prob;
        let delta = model
            .what_if_tech(&snapshot, 0, 0, &unit_id, &tech_id)
            .unwrap();
        assert!(delta.is_finite());
        assert!(
            model
                .what_if_tech(&snapshot, 0, 0, "unknown", &tech_id)
                .is_none()
        );
        let mut modified = snapshot.clone();
        let state = modified.rounds[0].players.get_mut(id).unwrap();
        for unit in state.units.iter_mut().filter(|unit| {
            unit.unit_id == unit_id && !unit.tech_ids.iter().any(|owned| owned == &tech_id)
        }) {
            unit.tech_ids.push(tech_id.clone());
        }
        let after = model.predict_round(&modified, 0, 0).unwrap().win_prob;
        assert!((after - before - delta).abs() < 1e-12);
    }

    /// Round indices with a decided fight and player 0's label.
    fn decided(snapshot: &MatchSnapshot) -> Vec<(usize, f64)> {
        snapshot
            .rounds
            .iter()
            .enumerate()
            .filter_map(|(index, round)| Some((index, round_target(snapshot, round)?)))
            .collect()
    }

    #[test]
    fn labels_follow_round_fight_results_and_skip_draws() {
        let mut snapshot = ranked();
        let rounds = decided(&snapshot);
        assert!(!rounds.is_empty() && rounds.len() <= snapshot.rounds.len());
        assert!(rounds.iter().any(|&(_, t)| t == 1.0) || rounds.iter().any(|&(_, t)| t == 0.0));
        let (index, target) = rounds[0];
        let outcome = snapshot.rounds[index].outcome.as_mut().unwrap();
        for player in &mut outcome.players {
            player.result = Some(FightResult::Win);
        }
        assert_eq!(round_target(&snapshot, &snapshot.rounds[index]), None);
        for player in &mut snapshot.rounds[index].outcome.as_mut().unwrap().players {
            player.result = Some(
                if (player.player_id == snapshot.meta.players[0].id) == (target == 1.0) {
                    FightResult::Win
                } else {
                    FightResult::Lose
                },
            );
        }
        assert_eq!(
            round_target(&snapshot, &snapshot.rounds[index]),
            Some(target)
        );
        let matches = training_matches(&[&snapshot]);
        assert_eq!(matches[0].len(), rounds.len());
    }

    fn ranked_matches() -> Vec<Vec<Sample>> {
        training_matches(&[&ranked()])
    }

    fn assert_symmetric(model: &impl Scorer, matches: &[Vec<Sample>]) {
        for &(x, _) in matches.iter().flatten() {
            let p = sigmoid(model.score(x));
            let q = sigmoid(model.score(negate(x)));
            assert!((p + q - 1.0).abs() < 1e-12, "{p} + {q} != 1");
        }
    }

    /// JSON may round the last bit of a float, so compare scores instead.
    fn assert_same_scores(a: &impl Scorer, b: &impl Scorer, matches: &[Vec<Sample>]) {
        for &(x, _) in matches.iter().flatten() {
            assert!((a.score(x) - b.score(x)).abs() < 1e-9);
        }
    }

    #[test]
    fn mlp_is_symmetric_deterministic_and_round_trips() {
        let matches = ranked_matches();
        let slices = matches.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let model = Mlp::train(&slices);
        assert_eq!(model, Mlp::train(&slices));
        assert_symmetric(&model, &matches);
        let json = serde_json::to_string(&model).unwrap();
        assert_same_scores(
            &serde_json::from_str::<Mlp>(&json).unwrap(),
            &model,
            &matches,
        );
    }

    #[test]
    fn gbdt_is_symmetric_deterministic_and_round_trips() {
        let matches = ranked_matches();
        let slices = matches.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let model = Gbdt::train(&slices);
        assert_eq!(model, Gbdt::train(&slices));
        assert_eq!(model.trees.len(), Gbdt::TREES);
        assert_symmetric(&model, &matches);
        let json = serde_json::to_string(&model).unwrap();
        assert_same_scores(
            &serde_json::from_str::<Gbdt>(&json).unwrap(),
            &model,
            &matches,
        );
    }

    #[test]
    fn benchmark_uses_match_grouped_folds_for_all_models() {
        let first = ranked();
        let second = tb_grbr::parse_replay(
            include_bytes!("../../../../fixtures/replays/draw-final-2379.grbr"),
            "draw-final-2379.grbr",
            Some(PatchData::bundled()),
        )
        .unwrap();
        assert!(benchmark_models(&[&first]).is_empty());
        let rows = benchmark_models(&[&first, &second]);
        let linear = SurrogateModel::evaluate_cv(&[&first, &second]);
        assert_eq!(rows.len(), 3);
        assert!((rows[0].cv_brier - linear.brier_score.unwrap()).abs() < 1e-12);
        for row in rows {
            assert_eq!(row.n_matches, 2);
            assert_eq!(row.n_rounds, decided(&first).len() + decided(&second).len());
            assert!(row.cv_brier.is_finite() && row.cv_log_loss.is_finite());
            assert!((0.0..=1.0).contains(&row.cv_accuracy));
        }
    }

    #[test]
    fn temperature_calibration_is_symmetric_and_improves_overconfident_logits() {
        let pairs = [
            (4.0, 1.0),
            (4.0, 1.0),
            (4.0, 0.0),
            (-4.0, 0.0),
            (-4.0, 0.0),
            (-4.0, 1.0),
        ];
        let swapped = pairs.map(|(s, y)| (-s, 1.0 - y));
        let temp = fit_temperature(&pairs);
        let temp_swapped = fit_temperature(&swapped);
        assert!(temp > 1.0 && temp.is_finite());
        assert!((temp - temp_swapped).abs() < 1e-12);
        let raw_brier: f64 = pairs
            .iter()
            .map(|&(s, y)| (sigmoid(s) - y).powi(2))
            .sum::<f64>()
            / pairs.len() as f64;
        let cal_brier: f64 = pairs
            .iter()
            .map(|&(s, y)| (sigmoid(s / temp) - y).powi(2))
            .sum::<f64>()
            / pairs.len() as f64;
        assert!(cal_brier < raw_brier, "{cal_brier} >= {raw_brier}");
    }

    #[test]
    fn checkpoint_defaults_and_validates_calibration_temperature() {
        let mut value = serde_json::to_value(SurrogateModel::baseline().checkpoint()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("calibration_temperature");
        let restored: SurrogateModel = serde_json::from_value(value).unwrap();
        assert_eq!(restored.checkpoint().calibration_temperature, 1.0);

        let mut bad = SurrogateModel::baseline().checkpoint().clone();
        for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            bad.calibration_temperature = invalid;
            assert!(SurrogateModel::try_from(bad.clone()).is_err());
        }
    }

    #[test]
    fn battle_held_out_cv_reports_calibration_bins_and_preserves_symmetry() {
        let first = ranked();
        let second = tb_grbr::parse_replay(
            include_bytes!("../../../../fixtures/replays/draw-final-2379.grbr"),
            "draw-final-2379.grbr",
            Some(PatchData::bundled()),
        )
        .unwrap();
        let model = SurrogateModel::train_baseline(&[&first, &second]);
        let temp = model.checkpoint().calibration_temperature;
        assert!(temp.is_finite() && temp > 0.0);
        for snapshot in [&first, &second] {
            let a = model.predict_match_curve(snapshot, 0);
            let b = model.predict_match_curve(snapshot, 1);
            for ((_, p), (_, q)) in a.into_iter().zip(b) {
                assert!((p + q - 1.0).abs() < 1e-12);
            }
        }

        let eval = SurrogateModel::evaluate_cv(&[&first, &second]);
        let bin_rounds: usize = eval.calibration_bins.iter().map(|b| b.count).sum();
        assert_eq!(bin_rounds, eval.n_rounds);
        for bin in &eval.calibration_bins {
            assert!(bin.count > 0);
            assert!(bin.lower >= 0.0 && bin.upper <= 1.0 && bin.lower < bin.upper);
            assert!(
                bin.mean_predicted >= bin.lower - 1e-12 && bin.mean_predicted <= bin.upper + 1e-12
            );
            assert!((0.0..=1.0).contains(&bin.empirical_win_rate));
        }

        let empty = SurrogateModel::evaluate_cv(&[&first]);
        assert!(empty.calibration_bins.is_empty());
    }
}
