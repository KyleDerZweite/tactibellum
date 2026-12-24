//! Loaded replays and the values derived from them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[cfg_attr(
    not(test),
    expect(clippy::wildcard_imports, reason = "framework prelude (leptos)")
)]
use leptos::prelude::*;
use leptos::task::spawn_local;
use tb_domain::MatchSnapshot;
use tb_domain::live::apply_match_ratings;
use tb_ui::player_names::PlayerNames;
use tb_ui::viewmodel::{
    HangarLoadout, MatchSummaryVM, infer_local_player_name, parse_players_from_filename,
    resolve_own_player_index, sort_newest_first,
};

use crate::desktop::DesktopRuntime;
use crate::errors::STORAGE_ERROR;
use crate::library;
use crate::storage::local_storage;

const LAST_REPLAY: &str = "tb.last-replay";
pub(crate) const DEMO_KEY: &str = "__demo__";

/// Snapshots by key (file path on desktop, content digest in the browser) with their file time.
type SnapshotMap = BTreeMap<String, (Option<u64>, Arc<MatchSnapshot>)>;

#[derive(Clone, Copy)]
pub(crate) struct ReplayStore {
    pub snapshots: RwSignal<SnapshotMap>,
    pub active_key: RwSignal<Option<String>>,
    pub load_error: RwSignal<Option<String>>,
    /// Bumped by every navigation so a slower load cannot take over the view.
    pub load_seq: RwSignal<u64>,
    /// The browser library has been read, successfully or not.
    pub library_ready: RwSignal<bool>,
    /// Desktop replay list generation whose files are all loaded.
    pub hydrated_generation: RwSignal<Option<u64>>,
}

impl ReplayStore {
    pub(crate) fn new() -> Self {
        Self {
            snapshots: RwSignal::new(SnapshotMap::new()),
            active_key: RwSignal::new(None),
            load_error: RwSignal::new(None),
            load_seq: RwSignal::new(0),
            library_ready: RwSignal::new(false),
            hydrated_generation: RwSignal::new(None),
        }
    }

    /// Restore replays kept in the browser and remember the last one opened.
    pub(crate) fn restore_browser_library(self) {
        let Self {
            snapshots,
            active_key,
            load_error,
            library_ready,
            ..
        } = self;
        spawn_local(async move {
            let previous = local_storage().and_then(|s| s.get_item(LAST_REPLAY).ok().flatten());
            match library::load().await {
                Ok(files) => {
                    let mut restored = BTreeMap::new();
                    for file in files {
                        if let Ok((key, snap)) = library::read(&file).await {
                            restored.insert(
                                key,
                                (Some((file.last_modified() / 1000.) as u64), Arc::new(snap)),
                            );
                        }
                    }
                    if active_key.get_untracked().is_none()
                        && let Some(key) = previous.filter(|k| restored.contains_key(k))
                    {
                        active_key.set(Some(key));
                    }
                    snapshots.update(|map| map.append(&mut restored));
                }
                Err(_) => load_error.set(Some(STORAGE_ERROR.into())),
            }
            library_ready.set(true);
        });
        Effect::new(move |_| {
            if let Some(key) = active_key.get().filter(|k| k.starts_with("imported-"))
                && let Some(storage) = local_storage()
            {
                let _ = storage.set_item(LAST_REPLAY, &key);
            }
        });
    }

    /// Load discovered desktop replays in the background, pruning deleted files
    /// and reloading any file whose `modified_unix` changed.
    pub(crate) fn hydrate_desktop_library(self, runtime: DesktopRuntime) {
        let Self {
            snapshots,
            load_error,
            hydrated_generation,
            ..
        } = self;
        Effect::new(move |_| {
            let generation = runtime.replay_list_generation.get();
            if generation == 0 {
                return;
            }
            let discovered: Vec<(String, Option<u64>)> = runtime.replays.with_untracked(|files| {
                files
                    .iter()
                    .map(|f| (f.path.clone(), f.modified_unix))
                    .collect()
            });
            let live_paths: BTreeMap<&str, Option<u64>> =
                discovered.iter().map(|(p, ts)| (p.as_str(), *ts)).collect();
            snapshots.update(|map| {
                map.retain(|k, (cached_ts, _)| {
                    if k == DEMO_KEY || k.starts_with("imported-") {
                        return true;
                    }
                    live_paths
                        .get(k.as_str())
                        .is_some_and(|disk_ts| disk_ts == cached_ts)
                });
            });
            spawn_local(async move {
                let mut batch: Vec<(String, Option<u64>, Arc<MatchSnapshot>)> = Vec::new();
                let mut first_error: Option<String> = None;
                for (path, mtime) in discovered {
                    if runtime.replay_list_generation.get_untracked() != generation {
                        return;
                    }
                    let already_fresh = snapshots.with_untracked(|m| {
                        m.get(&path)
                            .is_some_and(|(cached_ts, _)| *cached_ts == mtime)
                    });
                    if already_fresh {
                        continue;
                    }
                    match DesktopRuntime::load_replay_path(&path).await {
                        Ok(snap) => {
                            if runtime.replay_list_generation.get_untracked() != generation {
                                return;
                            }
                            batch.push((path, mtime, Arc::new(snap)));
                            if batch.len() >= 16 {
                                let to_insert = std::mem::take(&mut batch);
                                snapshots.update(|m| {
                                    for (p, ts, s) in to_insert {
                                        m.insert(p, (ts, s));
                                    }
                                });
                            }
                        }
                        Err(msg) => {
                            if runtime.replay_list_generation.get_untracked() != generation {
                                return;
                            }
                            if first_error.is_none() {
                                first_error = Some(msg);
                            }
                        }
                    }
                }
                if !batch.is_empty() && runtime.replay_list_generation.get_untracked() == generation
                {
                    snapshots.update(|m| {
                        for (p, ts, s) in batch {
                            m.insert(p, (ts, s));
                        }
                    });
                }
                if runtime.replay_list_generation.get_untracked() == generation {
                    if let Some(msg) = first_error {
                        load_error.set(Some(msg));
                    }
                    hydrated_generation.set(Some(generation));
                }
            });
        });
    }

    /// The configured player name, or the player seen in most replays when it is blank.
    pub(crate) fn effective_player(
        self,
        runtime: DesktopRuntime,
        is_desktop: bool,
        preferred_player: RwSignal<String>,
    ) -> Memo<String> {
        let snapshots = self.snapshots;
        Memo::new(move |_| {
            let manual = preferred_player.get();
            if !manual.trim().is_empty() {
                return manual;
            }
            snapshots.with(|map| {
                let from_snapshots = map.iter().filter_map(|(key, (_, snap))| {
                    let [first, second, ..] = snap.meta.players.as_slice() else {
                        return None;
                    };
                    (key != DEMO_KEY).then_some((first.name.as_str(), second.name.as_str()))
                });
                let from_filenames = if is_desktop {
                    runtime.replays.with(|files| {
                        files
                            .iter()
                            .filter(|file| !map.contains_key(&file.path))
                            .map(|file| parse_players_from_filename(&file.file_name))
                            .collect::<Vec<_>>()
                    })
                } else {
                    Vec::new()
                };
                let from_filenames = from_filenames
                    .iter()
                    .map(|(first, second)| (first.as_str(), second.as_str()));
                infer_local_player_name(from_snapshots.chain(from_filenames)).unwrap_or_default()
            })
        })
    }

    /// Match list combining desktop replay entries and loaded snapshots.
    pub(crate) fn match_summaries(
        self,
        runtime: DesktopRuntime,
        is_desktop: bool,
        effective_player: Memo<String>,
        player_names: PlayerNames,
    ) -> Memo<Vec<MatchSummaryVM>> {
        let snapshots = self.snapshots;
        Memo::new(move |_| {
            let now = now_unix_secs();
            let pref = effective_player.get();
            snapshots.with(|loaded| {
                runtime.ratings.with(|ratings| {
                    let mut out = Vec::with_capacity(loaded.len());
                    let mut seen = BTreeSet::new();

                    if is_desktop {
                        runtime.replays.with(|files| {
                            for f in files {
                                seen.insert(f.path.clone());
                                if let Some((_, snap)) = loaded.get(&f.path) {
                                    if ratings.is_empty() {
                                        out.push(MatchSummaryVM::from_snapshot(
                                            f.path.clone(),
                                            snap,
                                            f.modified_unix,
                                            now,
                                            &pref,
                                        ));
                                    } else {
                                        let mut rated = snap.as_ref().clone();
                                        apply_match_ratings(&mut rated, ratings);
                                        out.push(MatchSummaryVM::from_snapshot(
                                            f.path.clone(),
                                            &rated,
                                            f.modified_unix,
                                            now,
                                            &pref,
                                        ));
                                    }
                                } else {
                                    out.push(MatchSummaryVM::from_file_entry(
                                        f.path.clone(),
                                        &f.file_name,
                                        f.modified_unix,
                                        now,
                                        &pref,
                                    ));
                                }
                            }
                        });
                    }

                    for (key, (mtime, snap)) in loaded.iter().rev() {
                        if !seen.contains(key) {
                            if ratings.is_empty() {
                                out.push(MatchSummaryVM::from_snapshot(
                                    key.clone(),
                                    snap,
                                    *mtime,
                                    now,
                                    &pref,
                                ));
                            } else {
                                let mut rated = snap.as_ref().clone();
                                apply_match_ratings(&mut rated, ratings);
                                out.push(MatchSummaryVM::from_snapshot(
                                    key.clone(),
                                    &rated,
                                    *mtime,
                                    now,
                                    &pref,
                                ));
                            }
                        }
                    }
                    sort_newest_first(&mut out);
                    for summary in &mut out {
                        summary.player_name = player_names.display(&summary.player_name);
                        summary.opponent_name = player_names.display(&summary.opponent_name);
                    }
                    out
                })
            })
        })
    }

    /// The open match with the ratings known from the game log.
    pub(crate) fn active_snapshot(self, runtime: DesktopRuntime) -> Memo<Option<MatchSnapshot>> {
        let Self {
            snapshots,
            active_key,
            ..
        } = self;
        Memo::new(move |_| {
            let key = active_key.get()?;
            let mut snapshot =
                snapshots.with(|map| map.get(&key).map(|(_, s)| s.as_ref().clone()))?;
            runtime
                .ratings
                .with(|ratings| apply_match_ratings(&mut snapshot, ratings));
            Some(snapshot)
        })
    }

    /// Techs the player used per unit, most recent replay first, up to four per unit.
    pub(crate) fn recently_used_techs(self, effective_player: Memo<String>) -> HangarLoadout {
        let snapshots = self.snapshots;
        let pref = effective_player.get();
        snapshots.with(|map| {
            let mut entries: Vec<(Option<u64>, &MatchSnapshot)> = map
                .values()
                .map(|(ts, snap)| (*ts, snap.as_ref()))
                .collect();
            entries.sort_by_key(|a| std::cmp::Reverse(a.0));
            let mut inferred: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (_, snap) in entries {
                let own_idx = resolve_own_player_index(snap, &pref);
                let Some(own_player) = snap.meta.players.get(own_idx) else {
                    continue;
                };
                for round in snap.rounds.iter().rev() {
                    if let Some(state) = round.players.get(&own_player.id) {
                        for unit in &state.units {
                            let list = inferred.entry(unit.unit_id.clone()).or_default();
                            for tid in &unit.tech_ids {
                                if list.len() < 4 && !list.contains(tid) {
                                    list.push(tid.clone());
                                }
                            }
                        }
                    }
                }
            }
            inferred
        })
    }
}

fn now_unix_secs() -> u64 {
    (js_sys::Date::now() / 1000.0) as u64
}
