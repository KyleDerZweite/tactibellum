//! Shared coaching results. Trial counts describe scenarios, not calibrated odds.
use crate::counter_matrix::CounterMatrix;
use crate::decision::{Decision, Play};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub rows: Vec<Recommendation>,
    pub elapsed_ms: u64,
    pub evaluated: u32,
    pub refused: u32,
    pub refusal: Option<String>,
    pub cache_hits: u32,
    pub timed_out: bool,
    pub inferred: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recommendation {
    pub label: String,
    pub cost: u32,
    /// Enemy reactor damage minus own reactor damage.
    pub mean_margin: f64,
    /// Paired against saving on exactly the same completed scenarios.
    pub gain_vs_save: f64,
    pub worst_gain_vs_save: i64,
    pub matchup: Option<String>,
    pub worst_margin: i32,
    pub wins: u32,
    pub trials: u32,
    pub downside: String,
}

#[derive(Deserialize)]
struct Logistic {
    weights: [f64; 7],
    bias: f64,
}

#[derive(Deserialize)]
struct Context {
    policy: BTreeMap<String, Logistic>,
    opponent: BTreeMap<String, Logistic>,
}

#[derive(Deserialize)]
struct Priors {
    contextual: Context,
    policy: BTreeMap<String, f64>,
    opponent: BTreeMap<String, f64>,
}

fn priors() -> &'static Priors {
    static DATA: OnceLock<Priors> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../tools/coach/model.json"))
            .expect("bundled coaching priors")
    })
}

/// Prefer answers to repeated threats. Purchase frequency only breaks close
/// calls. The final score always comes from detailed paired fights.
pub fn priority(d: &Decision, p: &Play) -> f64 {
    rank(d, p, &priors().policy, &priors().contextual.policy)
}

pub fn opponent_priority(d: &Decision, p: &Play) -> f64 {
    rank(d, p, &priors().opponent, &priors().contextual.opponent)
}

fn rank(
    d: &Decision,
    p: &Play,
    prior: &BTreeMap<String, f64>,
    models: &BTreeMap<String, Logistic>,
) -> f64 {
    let (own, enemy) = if d.own_blue {
        (&d.blue, &d.red)
    } else {
        (&d.red, &d.blue)
    };
    let (Some(before), Some(after), Some(foe)) = (
        d.round.players.get(own),
        p.round.players.get(own),
        d.round.players.get(enemy),
    ) else {
        return 0.0;
    };
    let matrix = CounterMatrix::bundled();
    let mut score = 0.0_f64;
    for unit in &after.units {
        if before.units.iter().any(|u| u == unit) {
            continue;
        }
        let id = &unit.unit_id;
        let coverage = foe
            .units
            .iter()
            .map(|u| {
                let counter = matrix
                    .counter(&u.unit_id, id)
                    .map_or(0.0, |c| f64::from(c.score));
                if matrix.avoid(&u.unit_id, id).is_some() {
                    counter - 2.0
                } else {
                    counter
                }
            })
            .sum::<f64>()
            / foe.units.len().max(1) as f64;
        let round = d.round.round_number;
        let count = |state: &tb_domain::PlayerRoundState| {
            state
                .units
                .iter()
                .filter(|u| &u.unit_id == id)
                .count()
                .min(4) as f64
                / 4.
        };
        let likelihood = if let (Some(model), Some(hp), Some(other)) =
            (models.get(id), before.reactor_hp, foe.reactor_hp)
        {
            let features = [
                f64::from(round <= 3),
                f64::from((4..=6).contains(&round)),
                f64::from(round >= 7),
                count(before),
                count(foe),
                f64::from(before.unlocked_units.contains(id)),
                (hp as f64 - other as f64) / 2000.,
            ];
            let logit = model.bias
                + model
                    .weights
                    .iter()
                    .zip(features)
                    .map(|(w, x)| w * x)
                    .sum::<f64>();
            1. / (1. + (-logit).exp())
        } else {
            prior.get(id).copied().unwrap_or_default()
        };
        score = score.max(coverage + likelihood);
    }
    score
}

#[cfg(test)]
mod tests {
    #[test]
    fn purchase_priors_are_bounded() {
        let model = super::priors();
        for table in [&model.policy, &model.opponent] {
            assert!(!table.is_empty());
            assert!(
                table
                    .iter()
                    .all(|(id, p)| id.parse::<u32>().is_ok() && (0.0..=1.0).contains(p))
            );
        }
    }
}
