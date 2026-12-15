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
use tb_domain::{FightResult, MatchMode, PatchData, RoundSnapshot, catalog::UnitReferenceData};

use super::Result;

#[derive(Deserialize)]
struct Input {
    schema: u8,
    battle: String,
    round: u32,
    build: String,
    simulator_build: String,
    projection: Option<String>,
    mode: Option<MatchMode>,
    layout: Option<tb_combat::Deployment>,
    hp: Option<[i64; 2]>,
    next_hp: Option<[i64; 2]>,
    snapshot: Option<RoundSnapshot>,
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
    fast_scored: usize,
    fast_correct: usize,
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
    #[serde(skip)]
    projection: &'static str,
    status: &'static str,
    observed: Option<usize>,
    observed_damage: Option<[i64; 2]>,
    damage: Option<[i32; 2]>,
    fast_winner: Option<usize>,
    fast_ran: bool,
    elapsed_us: u128,
}

fn compute(row: Input) -> Prediction {
    let (observed, observed_damage) = row.observed();
    let mut result = Prediction {
        battle: row.battle,
        round: row.round,
        projection: match row.projection.as_deref() {
            Some("replay") => "replay",
            Some("snapshot") => "snapshot",
            Some("cross_build") => "cross_build",
            None if row.build == "2.0.0.5.2340" => "tournament_upgrade",
            _ => "unknown",
        },
        build: row.build,
        status: "no_layout",
        observed,
        observed_damage,
        damage: None,
        fast_winner: None,
        fast_ran: false,
        elapsed_us: 0,
    };
    if row.mode.is_some_and(|m| m != MatchMode::OneVsOne) {
        result.status = "unsupported_mode";
        return result;
    }
    let Some(layout) = row.layout else {
        return result;
    };
    if let Ok(board) = layout.snapshot() {
        result.fast_ran = true;
        result.fast_winner = tb_analysis::simulate_experimental_round(
            &board,
            "blue",
            "red",
            PatchData::bundled(),
            UnitReferenceData::bundled(),
            Default::default(),
        )
        .winner;
    }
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
            if p.fast_ran {
                self.fast_scored += 1;
                self.fast_correct += usize::from(p.fast_winner == p.observed);
            }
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

/// Keep measured game labels separate from the pinned engine's predictions.
/// Exclude identities, archive keys and wall-clock timings.
fn reference(layout: Option<tb_combat::Deployment>, result: &Prediction) -> serde_json::Value {
    serde_json::json!({
        "schema": "fight/v1",
        "source_build": result.build,
        "projection": result.projection,
        "round": result.round,
        "engine": "mechcore",
        "revision": tb_combat::REVISION,
        "simulator_build": tb_combat::game_build(),
        "deployment": layout,
        "status": result.status,
        "reference_damage": result.damage,
        "observed_damage": result.observed_damage,
        "observed_winner": result.observed
    })
}

pub(super) fn run(
    input: &Path,
    out: &Path,
    workers: usize,
    references: bool,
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
            .map(|line| -> Result<Input> {
                let row: Input = serde_json::from_str(&line?)?;
                if row.schema != 1
                    || row.simulator_build != tb_combat::game_build()
                    || row.layout.as_ref().is_some_and(|l| {
                        u32::try_from(l.round()) != Ok(row.round)
                            || l.build() != row.simulator_build
                    })
                {
                    return Err("unsupported schema or inconsistent simulator build/round".into());
                }
                Ok(row)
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
                            let job = queue.lock().unwrap().next();
                            let Some((i, row)) = job else { break };
                            let layout = if references { row.layout.clone() } else { None };
                            results.push((i, compute(row), layout));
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
        for (_, prediction, layout) in results {
            stats
                .entry(prediction.build.clone())
                .or_default()
                .add(&prediction);
            matches.insert(prediction.battle.clone());
            if references {
                serde_json::to_writer(&mut writer, &reference(layout, &prediction))?;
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
    fn reference_separates_game_and_engine_labels() {
        let layout =
            serde_json::from_str(include_str!("../../../fixtures/fight-2386.json")).unwrap();
        let row = Input {
            schema: 1,
            battle: "private".into(),
            round: 1,
            build: "2340".into(),
            simulator_build: tb_combat::game_build().into(),
            projection: Some("snapshot".into()),
            mode: None,
            layout: Some(layout),
            hp: Some([100, 100]),
            next_hp: Some([100, 90]),
            snapshot: None,
        };
        let saved = row.layout.clone();
        let fixture = reference(saved, &compute(row));
        assert_eq!(fixture["reference_damage"], serde_json::json!([300, 0]));
        assert_eq!(fixture["observed_damage"], serde_json::json!([0, 10]));
        assert_eq!(fixture["projection"], "snapshot");
        assert!(!fixture.to_string().contains("private"));
        assert!(fixture.get("elapsed_us").is_none());
        let restored: tb_combat::Deployment =
            serde_json::from_value(fixture["deployment"].clone()).unwrap();
        assert_eq!(restored.round(), 1);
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
