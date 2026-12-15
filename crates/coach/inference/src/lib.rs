//! Purchase priors for candidate ranking.
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use tb_actions::{Decision, Play};
use tb_analysis::counter_matrix::CounterMatrix;

#[derive(Deserialize)]
struct Logistic {
    weights: [f64; 7],
    bias: f64,
}

#[derive(Default, Deserialize)]
struct Context {
    policy: BTreeMap<String, Logistic>,
    opponent: BTreeMap<String, Logistic>,
}

#[derive(Default, Deserialize)]
struct Priors {
    contextual: Context,
    policy: BTreeMap<String, f64>,
    opponent: BTreeMap<String, f64>,
}

const MODEL: &[u8] = include_bytes!("../../../../models/purchase/v1/model.json");
const MANIFEST: &[u8] = include_bytes!("../../../../models/purchase/v1/manifest.json");

fn load(manifest: &[u8], model: &[u8]) -> Option<Priors> {
    use sha2::{Digest, Sha256};
    #[derive(Deserialize)]
    struct Manifest {
        build: String,
        feature_version: u32,
        sha256: String,
    }
    let metadata: Manifest = serde_json::from_slice(manifest).ok()?;
    if metadata.build != "2386"
        || metadata.feature_version != 1
        || metadata.sha256 != hex::encode(Sha256::digest(model))
    {
        return None;
    }
    serde_json::from_slice(model).ok()
}

fn priors() -> &'static Priors {
    static DATA: OnceLock<Priors> = OnceLock::new();
    // With empty priors the counter matrix alone determines shortlist priority.
    DATA.get_or_init(|| load(MANIFEST, MODEL).unwrap_or_default())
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
    fn rejects_damaged_weights_and_incompatible_features() {
        use super::{MANIFEST, MODEL, load};
        assert!(load(MANIFEST, b"{}").is_none());
        let mut meta: serde_json::Value = serde_json::from_slice(MANIFEST).unwrap();
        meta["feature_version"] = 2.into();
        assert!(load(&serde_json::to_vec(&meta).unwrap(), MODEL).is_none());
    }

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
