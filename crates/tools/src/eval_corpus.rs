//! Replay every corpus row independently, retaining refusals in the denominator.
use flate2::read::MultiGzDecoder;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{BufRead, BufReader, BufWriter, Write},
    path::Path,
    sync::{Mutex, atomic::AtomicBool},
    time::Instant,
};
use tb_domain::{FightResult, MatchMode, RoundSnapshot};

use super::Result;

#[derive(Deserialize)]
struct Input {
    schema: u8,
    battle: String,
    round: u32,
    build: String,
    simulator_build: String,
    mode: Option<MatchMode>,
    layout: Option<tb_combat::Deployment>,
    hp: Option<[i64; 2]>,
    next_hp: Option<[i64; 2]>,
    snapshot: Option<RoundSnapshot>,
    #[serde(default)]
    simulated: Option<serde::de::IgnoredAny>,
}

#[derive(Default, Serialize, Debug)]
struct Counts {
    rounds: usize,
    unsupported_mode: usize,
    no_layout: usize,
    refused: usize,
    settled: usize,
    labelled: usize,
    scored: usize,
    correct: usize,
    exact_damage: usize,
    damage_observations: usize,
    absolute_error: u64,
}

fn winner(damage: [i64; 2]) -> Option<usize> {
    match damage {
        [0, d] if d > 0 => Some(0),
        [d, 0] if d > 0 => Some(1),
        _ => None,
    }
}

impl Input {
    fn observed(&self) -> (Option<usize>, Option<[i64; 2]>) {
        if let (Some(hp), Some(next)) = (self.hp, self.next_hp) {
            let damage = [hp[0].saturating_sub(next[0]), hp[1].saturating_sub(next[1])];
            return (winner(damage), Some(damage));
        }
        let Some(outcome) = self.snapshot.as_ref().and_then(|r| r.outcome.as_ref()) else {
            return (None, None);
        };
        let (Some(a), Some(b)) = (outcome.player("0"), outcome.player("1")) else {
            return (None, None);
        };
        let label = match (a.result, b.result) {
            (Some(FightResult::Win), Some(FightResult::Lose)) => Some(0),
            (Some(FightResult::Lose), Some(FightResult::Win)) => Some(1),
            _ => None,
        };
        (
            label,
            b.damage_dealt.zip(a.damage_dealt).map(|(x, y)| [x, y]),
        )
    }
}

#[derive(Serialize)]
struct Prediction {
    battle: String,
    round: u32,
    build: String,
    status: &'static str,
    observed: Option<usize>,
    observed_damage: Option<[i64; 2]>,
    damage: Option<[i32; 2]>,
    elapsed_us: u128,
}

fn compute(row: Input) -> Prediction {
    let (observed, observed_damage) = row.observed();
    let mut result = Prediction {
        battle: row.battle,
        round: row.round,
        build: row.build,
        status: "no_layout",
        observed,
        observed_damage,
        damage: None,
        elapsed_us: 0,
    };
    if row.mode.is_some_and(|m| m != MatchMode::OneVsOne) {
        result.status = "unsupported_mode";
        return result;
    }
    let Some(layout) = row.layout else {
        return result;
    };
    let t = Instant::now();
    match tb_combat::fight(layout, &AtomicBool::new(false)) {
        Ok(damage) => {
            result.damage = Some(damage);
            result.status = "settled";
        }
        Err(_) => result.status = "refused",
    }
    result.elapsed_us = t.elapsed().as_micros();
    result
}

impl Counts {
    fn add(&mut self, p: &Prediction) {
        self.rounds += 1;
        if p.status == "unsupported_mode" {
            self.unsupported_mode += 1;
            return;
        }
        if p.observed.is_some() {
            self.labelled += 1;
        }
        let Some(damage) = p.damage else {
            if p.status == "refused" {
                self.refused += 1;
            } else {
                self.no_layout += 1;
            }
            return;
        };
        self.settled += 1;
        let damage = damage.map(i64::from);
        if p.observed.is_some() {
            self.scored += 1;
            self.correct += usize::from(winner(damage) == p.observed);
        }
        if let Some(obs) = p.observed_damage {
            self.damage_observations += 1;
            self.exact_damage += usize::from(obs == damage);
            for (a, b) in damage.into_iter().zip(obs) {
                self.absolute_error = self.absolute_error.saturating_add(a.abs_diff(b));
            }
        }
    }
}

/// The engine's verdict on one round, kept apart from the recorded labels.
#[derive(Serialize)]
struct Simulated {
    revision: &'static str,
    status: &'static str,
    damage: Option<[i32; 2]>,
}

/// Appends the simulated result to a source row and leaves the rest of it untouched.
fn annotate(line: &str, result: &Prediction) -> Result<String> {
    let row = line
        .trim_end()
        .strip_suffix('}')
        .ok_or("row is not a JSON object")?;
    let simulated = serde_json::to_string(&Simulated {
        revision: tb_combat::REVISION,
        status: result.status,
        damage: result.damage,
    })?;
    Ok(format!(r#"{row},"simulated":{simulated}}}"#))
}

pub(super) fn run(
    input: &Path,
    out: &Path,
    workers: usize,
    annotated: bool,
    limit: Option<usize>,
) -> Result<()> {
    if !(1..=16).contains(&workers) {
        return Err("workers must be between 1 and 16".into());
    }
    let source = BufReader::new(MultiGzDecoder::new(File::open(input)?));
    let mut writer = BufWriter::new(File::create_new(out)?);
    let mut stats = BTreeMap::<String, Counts>::new();
    let mut matches = BTreeSet::new();
    let mut lines = source.lines().take(limit.unwrap_or(usize::MAX));
    let mut total = 0;
    loop {
        let batch = lines
            .by_ref()
            .take(128)
            .map(|line| -> Result<(String, Input)> {
                let line = line?;
                let row: Input = serde_json::from_str(&line)?;
                if row.schema != 1
                    || row.simulator_build != tb_combat::game_build()
                    || row.layout.as_ref().is_some_and(|l| {
                        u32::try_from(l.round()) != Ok(row.round)
                            || l.build() != row.simulator_build
                    })
                {
                    return Err("unsupported schema or inconsistent simulator build/round".into());
                }
                if annotated && row.simulated.is_some() {
                    return Err("row already carries a simulated result".into());
                }
                Ok((line, row))
            })
            .collect::<Result<Vec<_>>>()?;
        if batch.is_empty() {
            break;
        }
        let queue = Mutex::new(batch.into_iter().enumerate());
        let mut results = std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..workers)
                .map(|_| {
                    scope.spawn(|| {
                        let mut results = Vec::new();
                        loop {
                            let job = queue.lock().expect("eval worker queue lock").next();
                            let Some((i, (line, row))) = job else {
                                break;
                            };
                            results.push((i, compute(row), line));
                        }
                        results
                    })
                })
                .collect();
            jobs.into_iter()
                .flat_map(|job| job.join().expect("combat worker failed"))
                .collect::<Vec<_>>()
        });
        results.sort_unstable_by_key(|(i, ..)| *i);
        for (_, prediction, line) in results {
            stats
                .entry(prediction.build.clone())
                .or_default()
                .add(&prediction);
            matches.insert(prediction.battle.clone());
            if annotated {
                writer.write_all(annotate(&line, &prediction)?.as_bytes())?;
            } else {
                serde_json::to_writer(&mut writer, &prediction)?;
            }
            writeln!(writer)?;
            total += 1;
        }
        writer.flush()?;
        if total % 1024 == 0 {
            eprintln!("Evaluated {total} rounds");
        }
    }
    if total == 0 {
        return Err("empty corpus".into());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"simulator":tb_combat::game_build(),"matches":matches.len(),"by_build":stats})
        )?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn annotation_keeps_the_source_row_and_the_recorded_label() {
        let line = serde_json::json!({
            "schema": 1,
            "battle": "battle",
            "round": 1,
            "build": "2340",
            "simulator_build": tb_combat::game_build(),
            "layout": serde_json::from_str::<serde_json::Value>(include_str!(
                "../../../fixtures/fight-2409.json"
            ))
            .unwrap(),
            "hp": [100, 100],
            "next_hp": [100, 90],
        })
        .to_string();
        let result = compute(serde_json::from_str(&line).unwrap());
        assert_eq!(result.observed_damage, Some([0, 10]));

        let annotated = annotate(&line, &result).unwrap();
        assert!(annotated.starts_with(line.trim_end_matches('}')));
        let row: serde_json::Value = serde_json::from_str(&annotated).unwrap();
        assert_eq!(row["simulated"]["damage"], serde_json::json!([338, 0]));
        assert_eq!(row["simulated"]["status"], "settled");
        assert_eq!(row["next_hp"], serde_json::json!([100, 90]));
    }

    #[test]
    fn only_a_single_damaged_reactor_identifies_a_winner() {
        assert_eq!(winner([1, 0]), Some(1));
        assert_eq!(winner([0, 2]), Some(0));
        for d in [[0, 0], [1, 1], [9, 1], [-1, 0]] {
            assert_eq!(winner(d), None);
        }
    }
}
