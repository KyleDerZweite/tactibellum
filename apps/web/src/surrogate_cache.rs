//! App-session and browser storage for the replay corpus fit.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tb_analysis::{SurrogateCheckpoint, SurrogateEval, SurrogateModel};
use tb_domain::{FightResult, MatchSnapshot};

use crate::local_storage;

// Bump when replay interpretation, fitting or simulation changes cached results.
const CACHE_PREFIX: &str = "tactibellum.surrogate_fit.v1.";
#[cfg(debug_assertions)]
const TTL_MS: f64 = 120_000.0;
#[cfg(not(debug_assertions))]
const TTL_MS: f64 = 86_400_000.0;

type Fit = (SurrogateModel, SurrogateEval);

/// Include replay contents because battle IDs may be missing or shared.
/// Keep corpus order because it determines the cross-validation folds.
pub(crate) fn corpus_key(
    snapshots: &[&MatchSnapshot],
    baseline: &SurrogateCheckpoint,
    local_player: &str,
) -> String {
    let mut h = Sha256::new();
    h.update(baseline.schema_version.to_le_bytes());
    h.update((baseline.trained_matches as u64).to_le_bytes());
    h.update((baseline.trained_rounds as u64).to_le_bytes());
    for w in &baseline.weights {
        h.update(w.to_bits().to_le_bytes());
    }
    h.update(baseline.bias.to_bits().to_le_bytes());
    h.update((local_player.len() as u64).to_le_bytes());
    h.update(local_player.as_bytes());
    h.update((snapshots.len() as u64).to_le_bytes());
    for snap in snapshots {
        if let Some(id) = &snap.meta.battle_id {
            h.update([1u8]);
            h.update((id.len() as u64).to_le_bytes());
            h.update(id.as_bytes());
        } else {
            h.update([0u8]);
        }
        h.update((snap.meta.players.len() as u64).to_le_bytes());
        for p in &snap.meta.players {
            h.update((p.id.len() as u64).to_le_bytes());
            h.update(p.id.as_bytes());
            h.update((p.name.len() as u64).to_le_bytes());
            h.update(p.name.as_bytes());
        }
        h.update((snap.rounds.len() as u64).to_le_bytes());
        for round in &snap.rounds {
            h.update(round.round_number.to_le_bytes());
            if let Some(outcome) = &round.outcome {
                h.update([1u8]);
                h.update((outcome.players.len() as u64).to_le_bytes());
                for po in &outcome.players {
                    h.update((po.player_id.len() as u64).to_le_bytes());
                    h.update(po.player_id.as_bytes());
                    let r: u8 = match po.result {
                        Some(FightResult::Win) => 1,
                        Some(FightResult::Lose) => 2,
                        Some(FightResult::Draw) => 3,
                        None => 0,
                    };
                    h.update([r]);
                    h.update(po.damage_dealt.unwrap_or(0).to_le_bytes());
                }
            } else {
                h.update([0u8]);
            }
            h.update((round.players.len() as u64).to_le_bytes());
            for (pid, state) in &round.players {
                h.update((pid.len() as u64).to_le_bytes());
                h.update(pid.as_bytes());
                h.update(state.reactor_hp.unwrap_or(-1).to_le_bytes());
                h.update(state.estimated_army_value.to_bits().to_le_bytes());
                h.update((state.units.len() as u64).to_le_bytes());
                for u in &state.units {
                    h.update((u.unit_id.len() as u64).to_le_bytes());
                    h.update(u.unit_id.as_bytes());
                    h.update([u.level]);
                    h.update((u.tech_ids.len() as u64).to_le_bytes());
                    for t in &u.tech_ids {
                        h.update((t.len() as u64).to_le_bytes());
                        h.update(t.as_bytes());
                    }
                }
            }
        }
    }
    format!("{CACHE_PREFIX}{}", hex::encode(h.finalize()))
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedFit {
    saved_at_ms: f64,
    fit: Fit,
}

impl CachedFit {
    fn is_fresh(&self, now_ms: f64) -> bool {
        (0.0..TTL_MS).contains(&(now_ms - self.saved_at_ms))
    }

    fn load(storage: &web_sys::Storage, key: &str) -> Option<Self> {
        let json = storage.get_item(key).ok().flatten()?;
        serde_json::from_str(&json).ok()
    }

    fn save(&self, storage: &web_sys::Storage, key: &str) {
        // Delete expired entries left behind when the loaded corpus changed.
        for index in (0..storage.length().unwrap_or_default()).rev() {
            if let Some(old_key) = storage.key(index).ok().flatten()
                && old_key.starts_with(CACHE_PREFIX)
                && Self::load(storage, &old_key)
                    .is_none_or(|entry| !entry.is_fresh(self.saved_at_ms))
            {
                let _ = storage.remove_item(&old_key);
            }
        }
        if let Ok(json) = serde_json::to_string(self) {
            let _ = storage.set_item(key, &json);
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct SurrogateCache {
    current: Option<(String, CachedFit)>,
}

impl SurrogateCache {
    /// Load the most recently saved local fit from browser storage without running a fit.
    pub(crate) fn load_latest(&mut self) -> Option<Fit> {
        let now_ms = js_sys::Date::now();
        if let Some((_, entry)) = &self.current
            && entry.is_fresh(now_ms)
        {
            return Some(entry.fit.clone());
        }
        let storage = local_storage()?;
        let mut newest: Option<(String, CachedFit)> = None;
        for index in 0..storage.length().unwrap_or_default() {
            if let Some(key) = storage.key(index).ok().flatten()
                && key.starts_with(CACHE_PREFIX)
                && let Some(entry) = CachedFit::load(&storage, &key)
                && entry.is_fresh(now_ms)
                && newest
                    .as_ref()
                    .is_none_or(|(_, best)| entry.saved_at_ms > best.saved_at_ms)
            {
                newest = Some((key, entry));
            }
        }
        let (key, entry) = newest?;
        let fit = entry.fit.clone();
        self.current = Some((key, entry));
        Some(fit)
    }

    pub(crate) fn get_cached(&mut self, key: &str) -> Option<Fit> {
        let now_ms = js_sys::Date::now();
        if let Some((current_key, entry)) = &self.current
            && current_key == key
            && entry.is_fresh(now_ms)
        {
            return Some(entry.fit.clone());
        }
        let storage = local_storage()?;
        let entry = CachedFit::load(&storage, key).filter(|entry| entry.is_fresh(now_ms))?;
        let fit = entry.fit.clone();
        self.current = Some((key.to_owned(), entry));
        Some(fit)
    }

    pub(crate) fn save_fit(&mut self, key: String, fit: Fit) -> Fit {
        let entry = CachedFit {
            saved_at_ms: js_sys::Date::now(),
            fit: fit.clone(),
        };
        if let Some(storage) = local_storage() {
            entry.save(&storage, &key);
        }
        self.current = Some((key, entry));
        fit
    }

    pub(crate) fn get_or_fit(
        &mut self,
        key: String,
        force: bool,
        compute: impl FnOnce() -> Fit,
    ) -> Fit {
        let now_ms = js_sys::Date::now();
        if !force
            && let Some((current_key, entry)) = &self.current
            && *current_key == key
            && entry.is_fresh(now_ms)
        {
            return entry.fit.clone();
        }

        let storage = local_storage();
        let saved = storage
            .as_ref()
            .filter(|_| !force)
            .and_then(|storage| CachedFit::load(storage, &key))
            .filter(|entry| entry.is_fresh(now_ms));
        let entry = saved.unwrap_or_else(|| {
            let fit = compute();
            let entry = CachedFit {
                saved_at_ms: js_sys::Date::now(),
                fit,
            };
            if let Some(storage) = &storage {
                entry.save(storage, &key);
            }
            entry
        });
        let fit = entry.fit.clone();
        self.current = Some((key, entry));
        fit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpus_key_changes_with_snapshot_content_model_and_player() {
        let snapshot = tb_grbr::parse_replay(
            include_bytes!("../../../fixtures/replays/ranked-2379.grbr"),
            "ranked-2379.grbr",
            Some(tb_domain::PatchData::bundled()),
        )
        .unwrap();
        let mut baseline = SurrogateModel::baseline().checkpoint().clone();
        let key = corpus_key(&[&snapshot], &baseline, "player");
        assert_eq!(key, corpus_key(&[&snapshot.clone()], &baseline, "player"));
        assert_ne!(key, corpus_key(&[], &baseline, "player"));
        assert_ne!(
            key,
            corpus_key(&[&snapshot, &snapshot], &baseline, "player")
        );
        assert_ne!(key, corpus_key(&[&snapshot], &baseline, "other"));

        let mut changed = snapshot.clone();
        changed.rounds[0].outcome = None;
        assert_ne!(key, corpus_key(&[&changed], &baseline, "player"));

        baseline.schema_version += 1;
        assert_ne!(key, corpus_key(&[&snapshot], &baseline, "player"));
        baseline.schema_version -= 1;
        baseline.trained_rounds += 1;
        assert_ne!(key, corpus_key(&[&snapshot], &baseline, "player"));
    }

    #[test]
    fn fit_expires_at_the_ttl_and_rejects_future_timestamps() {
        #[cfg(debug_assertions)]
        let expected_ttl = 120_000.0;
        #[cfg(not(debug_assertions))]
        let expected_ttl = 86_400_000.0;
        let saved_at_ms = 1_000.0;
        let entry = CachedFit {
            saved_at_ms,
            fit: SurrogateModel::fit(&[]),
        };
        assert!(entry.is_fresh(saved_at_ms));
        assert!(entry.is_fresh(saved_at_ms + expected_ttl - 1.0));
        assert!(!entry.is_fresh(saved_at_ms + expected_ttl));
        assert!(!entry.is_fresh(saved_at_ms - 1.0));
    }
}
