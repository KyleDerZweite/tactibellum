//! Offline import of the historical mechcore-replay tournament snapshot.
//! Keep pre-deployment comparisons separate from current-catalog combat metrics.

use tb_grbr::tournament as parse;

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use flate2::read::GzDecoder;
use serde::Serialize;
use tb_domain::privacy::{IdScope, Salt};

use super::Result;

#[derive(Serialize)]
struct Row<'a> {
    schema: u8,
    simulator_build: &'static str,
    layout: Option<&'a tb_combat::Deployment>,
    build: &'static str,
    event: &'a str,
    battle: &'a str,
    #[serde(flatten)]
    round: &'a parse::Round,
}

#[derive(Default)]
struct Benchmark {
    rounds: usize,
    decided: usize,
    correct: usize,
    ties: usize,
}

impl Benchmark {
    fn observe(&mut self, hp: [i64; 2], next: [i64; 2], value: [i64; 2]) {
        self.rounds += 1;
        // Only a one-sided HP loss gives a usable proxy. Never subtract untrusted integers.
        let winner = match (next[0].cmp(&hp[0]), next[1].cmp(&hp[1])) {
            (std::cmp::Ordering::Less, std::cmp::Ordering::Equal) => 1,
            (std::cmp::Ordering::Equal, std::cmp::Ordering::Less) => 0,
            _ => return,
        };
        self.decided += 1;
        self.ties += usize::from(value[0] == value[1]);
        self.correct += usize::from(value[winner] > value[1 - winner]);
    }
}

pub(super) fn run(archive: &Path, out: &Path, salt_file: &Path) -> Result<()> {
    let salt = Salt::new(std::fs::read(salt_file)?)?;
    let input = GzDecoder::new(BufReader::new(File::open(archive)?));
    let mut source = tar::Archive::new(input.take(512 * 1024 * 1024));
    let mut pending = tempfile::NamedTempFile::new_in(out.parent().unwrap_or(Path::new(".")))?;
    let mut writer = BufWriter::new(pending.as_file_mut());
    let mut seen = BTreeSet::new();
    let mut stats = Benchmark::default();
    let mut projected = 0;
    for entry in source.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path()?;
        let parts: Vec<_> = path
            .iter()
            .map(|s| s.to_str().unwrap_or_default())
            .collect();
        let [_, "tournaments", event, filename] = parts.as_slice() else {
            continue;
        };
        let Some(id) = filename.strip_suffix(".yaml") else {
            continue;
        };
        let battle = salt.pseudonym(IdScope::Battle, id);
        if id.is_empty() || !seen.insert(battle.clone()) {
            return Err("missing or duplicate tournament battle ID".into());
        }
        if entry.size() > 2 * 1024 * 1024 {
            return Err("tournament document exceeds 2 MiB".into());
        }
        let event = event.to_string();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes)?;
        let rounds = parse::parse(&bytes).map_err(|e| format!("document {}: {e}", seen.len()))?;
        let deployments = tb_combat::tournament(&bytes).unwrap_or_default();
        for r in &rounds {
            let layout = deployments.get(&r.number).and_then(|v| v.as_ref().ok());
            projected += usize::from(layout.is_some());
            stats.observe(r.hp, r.next_hp, r.army_value);
            serde_json::to_writer(
                &mut writer,
                &Row {
                    schema: 1,
                    simulator_build: tb_combat::game_build(),
                    layout,
                    build: parse::EXPECTED_BUILD,
                    event: &event,
                    battle: &battle,
                    round: r,
                },
            )?;
            writeln!(writer)?;
        }
    }
    if seen.is_empty() {
        return Err("no tournaments/<event>/*.yaml in source archive".into());
    }
    // Consume the gzip trailer, including its checksum, before publishing any output.
    let mut input = source.into_inner();
    std::io::copy(&mut input, &mut std::io::sink())?;
    if input.limit() == 0 {
        return Err("expanded tournament archive exceeds limit".into());
    }
    writer.flush()?;
    drop(writer);
    pending.persist_noclobber(out)?;
    println!(
        "Build 2340: {} matches, {} rounds, {} one-sided HP losses, {} excluded.",
        seen.len(),
        stats.rounds,
        stats.decided,
        stats.rounds - stats.decided
    );
    println!(
        "Projected {projected} detailed deployments on build {}.",
        tb_combat::game_build()
    );
    if stats.decided > 0 {
        println!(
            "Starting sell supply vs HP-loss proxy: {:.2}% ({} correct, {} ties at half credit).",
            100.0 * (stats.correct as f64 + stats.ties as f64 / 2.0) / stats.decided as f64,
            stats.correct,
            stats.ties
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    const SAMPLE_VALID: &str = include_str!("../../../../fixtures/tournament-2340.yaml");
    #[test]
    fn archive_rows_are_linked_anonymous_and_atomic() {
        use flate2::{Compression, write::GzEncoder};
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("input.tar.gz");
        let out = dir.path().join("rounds.jsonl");
        let salt = dir.path().join("salt");
        std::fs::write(&salt, [42; 32]).unwrap();
        let write_archive = |copies| {
            let gz = GzEncoder::new(
                std::fs::File::create(&archive).unwrap(),
                Compression::fast(),
            );
            let mut tar = tar::Builder::new(gz);
            let yaml = SAMPLE_VALID.replace(
                "kind: match",
                "kind: match\nblue: {name: private_player}\nmap_id: 1001",
            );
            for _ in 0..copies {
                let mut header = tar::Header::new_gnu();
                header.set_size(yaml.len() as u64);
                header.set_cksum();
                tar.append_data(
                    &mut header,
                    "root/tournaments/event/private_battle.yaml",
                    yaml.as_bytes(),
                )
                .unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap();
        };
        write_archive(2);
        assert!(run(&archive, &out, &salt).is_err());
        assert!(!out.exists());
        write_archive(1);
        run(&archive, &out, &salt).unwrap();
        let data = std::fs::read_to_string(&out).unwrap();
        assert!(!data.contains("private_"));
        let rows: Vec<Value> = data
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 2);
        assert!(rows[0]["battle"].is_string());
        assert_eq!(rows[0]["battle"], rows[1]["battle"]);
        assert_eq!(rows[0]["map_id"], 1001);
        assert_eq!(rows[0]["round"], 1);
        assert_eq!(rows[1]["round"], 2);
        assert_eq!(rows[0]["next_hp"], rows[1]["hp"]);
        assert!(rows[0]["opening"].is_array());
        assert!(rows[1].get("opening").is_none());
        assert!(run(&archive, &out, &salt).is_err());
        assert_eq!(std::fs::read_to_string(out).unwrap(), data);
    }

    #[test]
    fn only_one_sided_losses_count() {
        let mut stats = Benchmark::default();
        for next in [[3, 5], [5, 4], [5, 5], [4, 4], [6, 4]] {
            stats.observe([5, 5], next, [100, 200]);
        }
        stats.observe([5, 5], [-10, 5], [200, 200]);
        assert_eq!(
            (stats.rounds, stats.decided, stats.correct, stats.ties),
            (6, 3, 1, 1)
        );
    }
}
