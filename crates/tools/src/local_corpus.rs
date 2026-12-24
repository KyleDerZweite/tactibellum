//! Anonymized local replay corpus export for offline simulation and analysis.
//!
//! Reads all `.grbr` replays in a directory (across all modes) and writes one
//! gzip-compressed JSONL file with one record per round. All player and match
//! identity metadata is stripped; only a salted battle pseudonym and per-match
//! stable side indices (`"0"`, `"1"`, ...) are emitted.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use flate2::{Compression, write::GzEncoder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tb_domain::privacy::{IdScope, Salt};
use tb_domain::{
    DeploymentCheckpoint, MatchMode, MatchSnapshot, PatchData, PlayerRoundOutcome,
    PlayerRoundState, RoundOutcome, RoundSnapshot,
};

use super::Result;

const SCHEMA_VERSION: u8 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct RoundRecord {
    schema: u8,
    build: Option<String>,
    mode: MatchMode,
    map_id: Option<String>,
    battle: String,
    round: u32,
    snapshot: RoundSnapshot,
    simulator_build: String,
    projection: String,
    layout: Option<tb_combat::Deployment>,
}

#[derive(Default)]
struct Totals {
    files: usize,
    parsed: usize,
    skipped_parse: usize,
    skipped_duplicate: usize,
    rounds: usize,
}

fn collect_replays(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    paths.retain(|p| {
        p.is_file()
            && p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("grbr"))
    });
    paths.sort();
    Ok(paths)
}

fn battle_pseudonym(salt: &Salt, snapshot: &MatchSnapshot, raw_bytes: &[u8]) -> String {
    if let Some(id) = snapshot
        .meta
        .battle_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != tb_grbr::anonymize::BATTLE_ID)
    {
        return salt.pseudonym(IdScope::Battle, id);
    }
    let fallback = hex::encode(Sha256::digest(raw_bytes));
    salt.pseudonym(IdScope::Battle, &fallback)
}

fn build_player_id_map(snapshot: &MatchSnapshot) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut next_side = 0usize;
    let mut assign = |raw_id: &str| {
        if !map.contains_key(raw_id) {
            map.insert(raw_id.to_owned(), next_side.to_string());
            next_side += 1;
        }
    };

    for player in &snapshot.meta.players {
        assign(&player.id);
    }
    for round in &snapshot.rounds {
        for raw_id in round.players.keys() {
            assign(raw_id);
        }
        if let Some(outcome) = &round.outcome {
            for player in &outcome.players {
                assign(&player.player_id);
            }
        }
    }
    map
}

fn anonymize_player_state(state: &PlayerRoundState, side_id: String) -> PlayerRoundState {
    PlayerRoundState {
        // What earlier rounds left standing takes part in the fight and identifies nobody.
        checkpoint: DeploymentCheckpoint {
            constructions: state.standing_constructions().cloned().collect(),
            tower_strengthen_levels: state.checkpoint.tower_strengthen_levels.clone(),
            standing_zones: state.checkpoint.standing_zones.clone(),
            ..Default::default()
        },
        player_id: side_id,
        specialist_id: state.specialist_id.clone(),
        active_officer_ids: state.active_officer_ids.clone(),
        supply_spent: state.supply_spent,
        checkpoint_supply: state.checkpoint_supply,
        supply_available: state.supply_available,
        estimated_army_value: state.estimated_army_value,
        deployments_used: state.deployments_used,
        reactor_hp: state.reactor_hp,
        unlocked_units: state.unlocked_units.clone(),
        active_spells: state.active_spells.clone(),
        tower_upgrades: state.tower_upgrades.clone(),
        devices: state.devices.clone(),
        units: state.units.clone(),
        removed_units: state.removed_units.clone(),
        actions: state.actions.clone(),
    }
}

fn anonymize_outcome(outcome: &RoundOutcome, id_map: &BTreeMap<String, String>) -> RoundOutcome {
    let players = outcome
        .players
        .iter()
        .map(|p| PlayerRoundOutcome {
            player_id: id_map
                .get(&p.player_id)
                .cloned()
                .expect("player_id mapped before anonymization"),
            result: p.result,
            reactor_hp_before: p.reactor_hp_before,
            reactor_hp_after: p.reactor_hp_after,
            damage_dealt: p.damage_dealt,
            alive_mech_count: p.alive_mech_count,
            fight: p.fight.clone(),
        })
        .collect();
    RoundOutcome {
        source: outcome.source,
        players,
    }
}

fn anonymize_round(round: &RoundSnapshot, id_map: &BTreeMap<String, String>) -> RoundSnapshot {
    let mut players = BTreeMap::new();
    for (raw_id, state) in &round.players {
        let side_id = id_map
            .get(raw_id)
            .cloned()
            .expect("player_id mapped before anonymization");
        players.insert(side_id.clone(), anonymize_player_state(state, side_id));
    }
    let outcome = round.outcome.as_ref().map(|o| anonymize_outcome(o, id_map));
    RoundSnapshot {
        round_number: round.round_number,
        players,
        outcome,
    }
}

pub(super) fn run(dir: &Path, out: &Path, salt_file: &Path) -> Result<()> {
    if out.exists() {
        return Err(format!("output already exists: {}", out.display()).into());
    }
    let salt = Salt::new(fs::read(salt_file)?)?;
    let paths = collect_replays(dir)?;
    if paths.is_empty() {
        return Err(format!("no .grbr replays found in {}", dir.display()).into());
    }

    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut pending = tempfile::NamedTempFile::new_in(parent)?;
    let mut encoder = GzEncoder::new(
        BufWriter::new(pending.as_file_mut()),
        Compression::default(),
    );

    let patch = PatchData::bundled();
    let mut seen_battles = BTreeSet::new();
    let mut totals = Totals {
        files: paths.len(),
        ..Totals::default()
    };

    for path in &paths {
        let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let Ok(match_snapshot) = tb_grbr::parse_replay(&bytes, "", Some(patch)) else {
            totals.skipped_parse += 1;
            continue;
        };

        let battle = battle_pseudonym(&salt, &match_snapshot, &bytes);
        if !seen_battles.insert(battle.clone()) {
            totals.skipped_duplicate += 1;
            continue;
        }

        totals.parsed += 1;
        let id_map = build_player_id_map(&match_snapshot);
        // Only the simulator's own build can be read natively. Older replays fall back to
        // their reconstructed boards and keep the recorded build on every row.
        let mut layouts = tb_combat::replay(&bytes).unwrap_or_default();
        let mut seed = None;
        for round in &match_snapshot.rounds {
            let snapshot = anonymize_round(round, &id_map);
            let (projection, layout) = if match_snapshot.meta.mode != MatchMode::OneVsOne {
                ("unsupported_mode", None)
            } else if snapshot
                .players
                .values()
                .flat_map(|p| &p.actions)
                .any(|a| a.kind == tb_domain::ActionKind::Concede)
            {
                ("concession", None)
            } else {
                match layouts.remove(&round.round_number) {
                    Some(Ok(layout)) => ("replay", Some(layout)),
                    Some(Err(reason)) if reason == tb_combat::INCOMPLETE => ("incomplete", None),
                    Some(Err(reason)) if reason == "concession" => ("concession", None),
                    _ => {
                        let map = match_snapshot
                            .meta
                            .map_id
                            .as_deref()
                            .and_then(|v| v.parse().ok());
                        if snapshot.players.values().any(|p| p.units.is_empty()) {
                            ("missing_army", None)
                        } else {
                            match tb_combat::from_snapshot(&snapshot, "0", "1", map) {
                                Ok(mut layout) if serde_json::to_vec(&layout).is_ok() => {
                                    layout.apply_recorded_seed(
                                        *seed.get_or_insert_with(|| {
                                            tb_combat::recorded_seed(&bytes)
                                        }),
                                    );
                                    ("snapshot", Some(layout))
                                }
                                _ => ("unavailable", None),
                            }
                        }
                    }
                }
            };
            let record = RoundRecord {
                schema: SCHEMA_VERSION,
                simulator_build: tb_combat::game_build().into(),
                projection: projection.into(),
                layout,
                build: match_snapshot.meta.game_version.clone(),
                mode: match_snapshot.meta.mode,
                map_id: match_snapshot.meta.map_id.clone(),
                battle: battle.clone(),
                round: round.round_number,
                snapshot,
            };
            serde_json::to_writer(&mut encoder, &record)?;
            writeln!(encoder)?;
            totals.rounds += 1;
        }
    }

    if totals.parsed == 0 {
        return Err("no readable .grbr replays found".into());
    }

    let mut writer = encoder.finish()?;
    writer.flush()?;
    drop(writer);
    pending.persist_noclobber(out)?;

    println!(
        "Exported {} rounds from {} matches ({} files scanned, {} unreadable, {} duplicates skipped) to {}.",
        totals.rounds,
        totals.parsed,
        totals.files,
        totals.skipped_parse,
        totals.skipped_duplicate,
        out.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    fn fixtures_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/replays")
    }

    fn read_gzip_text(path: &Path) -> String {
        let file = fs::File::open(path).unwrap();
        let mut decoder = GzDecoder::new(file);
        let mut text = String::new();
        decoder.read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn exports_all_modes_anonymized_and_deterministic() {
        let dir = tempfile::tempdir().unwrap();
        let salt_file = dir.path().join("salt");
        fs::write(&salt_file, [7u8; 32]).unwrap();
        let out_a = dir.path().join("corpus-a.jsonl.gz");
        let out_b = dir.path().join("corpus-b.jsonl.gz");

        let replays = fixtures_dir();
        run(&replays, &out_a, &salt_file).unwrap();
        run(&replays, &out_b, &salt_file).unwrap();

        let text_a = read_gzip_text(&out_a);
        let text_b = read_gzip_text(&out_b);
        assert_eq!(text_a, text_b);
        assert!(!text_a.is_empty());

        let mut modes = BTreeSet::new();
        let mut record_count = 0usize;
        for line in text_a.lines() {
            let record: RoundRecord = serde_json::from_str(line).unwrap();
            assert_eq!(record.schema, SCHEMA_VERSION);
            assert_eq!(record.battle.len(), 32);
            assert_eq!(record.round, record.snapshot.round_number);
            modes.insert(format!("{:?}", record.mode));

            for (key, state) in &record.snapshot.players {
                assert!(key.chars().all(|c| c.is_ascii_digit()));
                assert_eq!(key, &state.player_id);
            }
            if let Some(outcome) = &record.snapshot.outcome {
                for player in &outcome.players {
                    assert!(player.player_id.chars().all(|c| c.is_ascii_digit()));
                }
            }
            record_count += 1;
        }

        assert!(record_count > 0);
        let battles: BTreeSet<_> = text_a
            .lines()
            .map(|line| serde_json::from_str::<RoundRecord>(line).unwrap().battle)
            .collect();
        assert_eq!(battles.len(), collect_replays(&replays).unwrap().len());
        assert!(modes.contains("OneVsOne"));
        assert!(modes.contains("Ffa"));

        // Verify no fixture identity metadata or filenames leak into the output.
        let patch = PatchData::bundled();
        for path in collect_replays(&replays).unwrap() {
            let stem = path.file_stem().unwrap().to_string_lossy();
            assert!(!text_a.contains(stem.as_ref()), "filename leaked: {stem}");

            let bytes = fs::read(&path).unwrap();
            let parsed = tb_grbr::parse_replay(&bytes, "", Some(patch)).unwrap();
            if let Some(battle_id) = parsed.meta.battle_id.as_deref().filter(|s| !s.is_empty()) {
                assert!(!text_a.contains(battle_id), "battle_id leaked");
            }
            if let Some(played_at) = parsed
                .meta
                .played_at
                .as_deref()
                .filter(|s| !s.is_empty() && *s != "0")
            {
                assert!(!text_a.contains(played_at), "played_at leaked");
            }
            for player in &parsed.meta.players {
                if !player.name.is_empty() {
                    assert!(!text_a.contains(&player.name), "player name leaked");
                }
                if player.id.len() > 2 {
                    assert!(!text_a.contains(&player.id), "player id leaked");
                }
            }
        }
    }

    #[test]
    fn export_keeps_what_earlier_rounds_left_standing() {
        let dir = tempfile::tempdir().unwrap();
        let salt_file = dir.path().join("salt");
        fs::write(&salt_file, [7u8; 32]).unwrap();
        let out = dir.path().join("corpus.jsonl.gz");
        run(&fixtures_dir().join("2409"), &out, &salt_file).unwrap();
        let (mut walls, mut towers, mut zones) = (0, 0, 0);
        for line in read_gzip_text(&out).lines() {
            let record: RoundRecord = serde_json::from_str(line).unwrap();
            assert_eq!(record.projection, "replay");
            for checkpoint in record.snapshot.players.values().map(|p| &p.checkpoint) {
                walls += checkpoint.constructions.len();
                towers += usize::from(checkpoint.tower_strengthen_levels.iter().any(|l| *l > 0));
                zones += checkpoint.standing_zones.len();
                // Seeds would link the export to the original match.
                assert!(checkpoint.system_seed.is_none());
            }
        }
        assert!(walls > 0 && towers > 0 && zones > 0);
    }

    #[test]
    fn refuses_to_overwrite_existing_output() {
        let dir = tempfile::tempdir().unwrap();
        let salt_file = dir.path().join("salt");
        fs::write(&salt_file, [9u8; 32]).unwrap();
        let out = dir.path().join("existing.jsonl.gz");
        fs::write(&out, b"keep").unwrap();

        let err = run(&fixtures_dir(), &out, &salt_file).unwrap_err();
        assert!(err.to_string().contains("already exists"));
        assert_eq!(fs::read(&out).unwrap(), b"keep");
    }

    #[test]
    fn rejects_short_salt_and_empty_dir() {
        let dir = tempfile::tempdir().unwrap();
        let short_salt = dir.path().join("short-salt");
        fs::write(&short_salt, b"too-short").unwrap();
        let out = dir.path().join("out.jsonl.gz");
        assert!(run(&fixtures_dir(), &out, &short_salt).is_err());

        let valid_salt = dir.path().join("valid-salt");
        fs::write(&valid_salt, [1u8; 16]).unwrap();
        let empty_dir = dir.path().join("empty");
        fs::create_dir(&empty_dir).unwrap();
        assert!(run(&empty_dir, &out, &valid_salt).is_err());
    }
}
