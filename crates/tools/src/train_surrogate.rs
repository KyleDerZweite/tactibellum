use std::fs;
use std::io::Write;
use std::path::Path;

use tb_analysis::{SurrogateModel, benchmark_models};
use tb_domain::PatchData;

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

    let mut snapshots = Vec::new();
    let mut skipped = 0usize;
    for path in &paths {
        let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let file_name = path.file_name().unwrap_or_default().to_string_lossy();
        match tb_grbr::parse_replay(&bytes, &file_name, Some(PatchData::bundled())) {
            Ok(snapshot) => snapshots.push(snapshot),
            Err(_) => skipped += 1,
        }
    }
    let snapshots = snapshots.iter().collect::<Vec<_>>();
    if benchmark {
        let rows = benchmark_models(&snapshots);
        let Some(first) = rows.first() else {
            return Err("benchmark requires at least two decided 1v1 matches".into());
        };
        println!(
            "Parsed {} replays (skipped {}). Match-grouped CV over {} matches and {} rounds.",
            snapshots.len(),
            skipped,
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
        return Err("no decided 1v1 replay with eligible rounds".into());
    }
    println!(
        "Parsed {} replays (skipped {}). Trained on {} matches and {} rounds.",
        snapshots.len(),
        skipped,
        checkpoint.trained_matches,
        checkpoint.trained_rounds
    );
    match checkpoint.cv_accuracy.zip(checkpoint.cv_brier) {
        Some((accuracy, brier)) => println!(
            "Held-out match CV accuracy {:.1}%, Brier {:.3}.",
            100.0 * accuracy,
            brier
        ),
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
