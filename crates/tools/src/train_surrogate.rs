use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::Path;

use tb_analysis::surrogate::CalibrationBin;
use tb_analysis::{SurrogateModel, benchmark_models};
use tb_domain::{MatchSnapshot, PatchData};

const DEFAULT_TARGET_BUILD: &str = "2386";
fn game_version_build(game_version: Option<&str>) -> Option<&str> {
    game_version
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .and_then(|version| version.rsplit('.').next())
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
}

fn matches_target_build(snapshot: &MatchSnapshot, target_build: &str) -> bool {
    game_version_build(snapshot.meta.game_version.as_deref()) == Some(target_build)
}

fn filter_by_build<'a>(
    snapshots: &'a [MatchSnapshot],
    target_build: &str,
) -> (Vec<&'a MatchSnapshot>, usize) {
    let mut kept = Vec::new();
    let mut skipped_build = 0usize;
    for snapshot in snapshots {
        if matches_target_build(snapshot, target_build) {
            kept.push(snapshot);
        } else {
            skipped_build += 1;
        }
    }
    (kept, skipped_build)
}

fn format_top_bucket(bins: &[CalibrationBin]) -> Option<String> {
    let top = bins.last()?;
    Some(format!(
        "[{:.2}, {:.2}): n={}, pred={:.3}, obs={:.3}",
        top.lower, top.upper, top.count, top.mean_predicted, top.empirical_win_rate
    ))
}

fn format_promotion_context(
    cv_brier: f64,
    cv_bins: &[CalibrationBin],
    bundled: &tb_analysis::surrogate::SurrogateEval,
) -> String {
    let mut out = String::new();
    if let Some(bundled_brier) = bundled.brier_score {
        let delta = cv_brier - bundled_brier;
        let _ = writeln!(
            out,
            "Bundled reference on same {} matches and {} decided 1v1 rounds: Brier {:.4} (candidate CV {:.4}, delta {:+.4}).",
            bundled.n_matches, bundled.n_rounds, bundled_brier, cv_brier, delta
        );
    }
    if let Some(top) = format_top_bucket(cv_bins) {
        let _ = writeln!(out, "Candidate CV top bucket {top}.");
    }
    if let Some(top) = format_top_bucket(&bundled.calibration_bins) {
        let _ = writeln!(out, "Bundled reference top bucket {top}.");
    }
    out
}

fn format_calibration_bins(bins: &[CalibrationBin]) -> String {
    let mut out = String::new();
    for bin in bins {
        let _ = writeln!(
            out,
            "  [{:.2}, {:.2}): n={:>4}, pred={:.3}, actual={:.3}",
            bin.lower, bin.upper, bin.count, bin.mean_predicted, bin.empirical_win_rate
        );
    }
    out
}

pub fn run(replay_dir: &Path, out: &Path, benchmark: bool) -> super::Result<()> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(replay_dir)? {
        let path = entry?.path();
        if path.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("grbr"))
        {
            paths.push(path);
        }
    }
    paths.sort();

    let mut parsed_snapshots = Vec::new();
    let mut skipped_parse = 0usize;
    for path in &paths {
        let bytes = fs::read(path).map_err(|error| format!("failed to read replay: {error}"))?;
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        match tb_grbr::parse_replay(&bytes, &file_name, Some(PatchData::bundled())) {
            Ok(snapshot) => parsed_snapshots.push(snapshot),
            Err(_) => skipped_parse += 1,
        }
    }
    let (snapshots, skipped_build) = filter_by_build(&parsed_snapshots, DEFAULT_TARGET_BUILD);

    if benchmark {
        let rows = benchmark_models(&snapshots);
        let Some(first) = rows.first() else {
            return Err(format!(
                "benchmark requires at least two decided 1v1 build-{DEFAULT_TARGET_BUILD} matches (skipped {skipped_parse} parse, {skipped_build} non-{DEFAULT_TARGET_BUILD} build)"
            )
            .into());
        };
        println!(
            "Parsed {} build-{} replays (skipped {} parse, {} non-{} build). Match-grouped CV over {} matches and {} rounds.",
            snapshots.len(),
            DEFAULT_TARGET_BUILD,
            skipped_parse,
            skipped_build,
            DEFAULT_TARGET_BUILD,
            first.n_matches,
            first.n_rounds
        );
        println!(
            "{:<16} {:>12} {:>9} {:>12} {:>12}",
            "Model", "CV accuracy", "CV Brier", "CV log-loss", "Train Brier"
        );
        for row in &rows {
            println!(
                "{:<16} {:>11.1}% {:>9.4} {:>12.4} {:>12.4}",
                row.model,
                100.0 * row.cv_accuracy,
                row.cv_brier,
                row.cv_log_loss,
                row.train_brier
            );
        }
        return Ok(());
    }
    let model = SurrogateModel::train_baseline(&snapshots);
    let checkpoint = model.checkpoint();
    if checkpoint.trained_matches == 0 {
        return Err(format!(
            "no decided 1v1 build-{DEFAULT_TARGET_BUILD} replay with eligible rounds (skipped {skipped_parse} parse, {skipped_build} non-{DEFAULT_TARGET_BUILD} build)"
        )
        .into());
    }
    println!(
        "Parsed {} build-{} replays (skipped {} parse, {} non-{} build). Trained on {} matches and {} rounds.",
        snapshots.len(),
        DEFAULT_TARGET_BUILD,
        skipped_parse,
        skipped_build,
        DEFAULT_TARGET_BUILD,
        checkpoint.trained_matches,
        checkpoint.trained_rounds
    );
    match checkpoint.cv_accuracy.zip(checkpoint.cv_brier) {
        Some((accuracy, brier)) => {
            println!(
                "Held-out match CV accuracy {:.1}%, Brier {:.3}, temperature {:.3}.",
                100.0 * accuracy,
                brier,
                checkpoint.calibration_temperature
            );
            let cv = SurrogateModel::evaluate_cv(&snapshots);
            let bundled = SurrogateModel::baseline().evaluate_snapshots(&snapshots);
            print!(
                "{}",
                format_promotion_context(brier, &cv.calibration_bins, &bundled)
            );
            if !cv.calibration_bins.is_empty() {
                println!("Held-out calibration bins:");
                print!("{}", format_calibration_bins(&cv.calibration_bins));
            }
        }
        None => println!("Held-out match CV requires at least two eligible matches."),
    }

    let parent = out
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut file, checkpoint)?;
    writeln!(file)?;
    file.persist(out)?;
    println!("Wrote {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_build_and_scores_the_same_rounds() {
        let replay = tb_grbr::parse_replay(
            include_bytes!("../../../fixtures/replays/overconfidence-2386.grbr"),
            "",
            Some(PatchData::bundled()),
        )
        .unwrap();
        let mut older = replay.clone();
        older.meta.game_version = Some("2379".into());
        let corpus = [older, replay];
        let (refs, skipped) = filter_by_build(&corpus, DEFAULT_TARGET_BUILD);
        assert_eq!(skipped, 1);
        let eval = SurrogateModel::baseline().evaluate_snapshots(&refs);
        assert_eq!((eval.n_matches, eval.n_rounds), (1, 8));
        assert!(format_top_bucket(&eval.calibration_bins).is_some());
    }

    #[test]
    fn extracts_game_version_last_segment() {
        assert_eq!(game_version_build(Some("2.1.0.2.2386")), Some("2386"));
        assert_eq!(game_version_build(Some("2386")), Some("2386"));
        assert_eq!(game_version_build(Some(" 2.1.0.2.2379 ")), Some("2379"));
        assert_eq!(game_version_build(Some("")), None);
        assert_eq!(game_version_build(Some("2.1.0.")), None);
        assert_eq!(game_version_build(None), None);
    }

    #[test]
    fn formats_calibration_bins_with_counts_and_rates() {
        let bins = vec![
            CalibrationBin {
                lower: 0.1,
                upper: 0.2,
                count: 5,
                mean_predicted: 0.145,
                empirical_win_rate: 0.2,
            },
            CalibrationBin {
                lower: 0.8,
                upper: 0.9,
                count: 12,
                mean_predicted: 0.84,
                empirical_win_rate: 0.75,
            },
        ];
        let rendered = format_calibration_bins(&bins);
        assert!(rendered.contains("[0.10, 0.20): n=   5, pred=0.145, actual=0.200"));
        assert!(rendered.contains("[0.80, 0.90): n=  12, pred=0.840, actual=0.750"));
        assert_eq!(
            format_top_bucket(&bins).as_deref(),
            Some("[0.80, 0.90): n=12, pred=0.840, obs=0.750")
        );
    }
}
