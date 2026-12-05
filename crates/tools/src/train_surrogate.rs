use std::fs;
use std::io::Write;
use std::path::Path;

use tb_analysis::SurrogateModel;
use tb_domain::PatchData;

pub fn run(replay_dir: &Path, out: &Path) -> super::Result<()> {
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
