//! Finds `.grbr` replay files on disk and loads them into snapshots.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
#[cfg(target_os = "linux")]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use tb_domain::{MatchSnapshot, PatchData};

use crate::IngestError;

/// Deepest folder level below the scan root that is searched.
const MAX_SCAN_DEPTH: usize = 3;

/// A replay file found by [`scan_replays`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayEntry {
    pub path: PathBuf,
    pub file_name: String,
    pub size_bytes: u64,
    pub modified_unix: Option<u64>,
}

/// List `.grbr` files in `root` and up to three folder levels below it,
/// newest first. Symlinks are skipped; unreadable subfolders are ignored. Boards exported for
/// the game are left out.
pub fn scan_replays(root: &Path) -> Result<Vec<ReplayEntry>, IngestError> {
    let mut entries = Vec::new();
    scan_dir(root, 0, &mut entries).map_err(|e| IngestError::io(root, e))?;
    entries.sort_by(|a, b| {
        b.modified_unix
            .cmp(&a.modified_unix)
            .then_with(|| a.file_name.cmp(&b.file_name))
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(entries)
}

fn scan_dir(dir: &Path, depth: usize, out: &mut Vec<ReplayEntry>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        // `file_type()` does not follow symlinks, so symlinked dirs and files are skipped.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            if depth < MAX_SCAN_DEPTH {
                // A subfolder that vanished or is unreadable does not fail the scan.
                let _ = scan_dir(&path, depth + 1, out);
            }
        } else if file_type.is_file() && is_replay(&path) {
            let Ok(meta) = entry.metadata() else { continue };
            out.push(ReplayEntry {
                file_name: entry.file_name().to_string_lossy().into_owned(),
                size_bytes: meta.len(),
                modified_unix: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs()),
                path,
            });
        }
    }
    Ok(())
}

fn is_replay(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("grbr"))
        && !path.file_name().is_some_and(|name| {
            name.to_string_lossy()
                .starts_with(tb_grbr::BOARD_FILE_PREFIX)
        })
}

fn open_nonblocking(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    {
        // Linux `O_NONBLOCK` prevents opening a FIFO without a writer from blocking.
        const O_NONBLOCK: i32 = 0o4000;
        opts.custom_flags(O_NONBLOCK);
    }
    opts.open(path)
}

/// Read and parse one replay against the bundled patch data.
pub fn load_replay(path: &Path) -> Result<MatchSnapshot, IngestError> {
    let max = tb_grbr::MAX_REPLAY_BYTES as u64;
    let file = open_nonblocking(path).map_err(|e| IngestError::io(path, e))?;
    let meta = file.metadata().map_err(|e| IngestError::io(path, e))?;
    if !meta.is_file() {
        return Err(IngestError::io(
            path,
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "replay path is not a regular file",
            ),
        ));
    }
    let size = meta.len();
    if size > max {
        return Err(IngestError::TooLarge {
            path: path.to_path_buf(),
            size,
            max,
        });
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| IngestError::io(path, e))?;
    if bytes.len() as u64 > max {
        return Err(IngestError::TooLarge {
            path: path.to_path_buf(),
            size: bytes.len() as u64,
            max,
        });
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    tb_grbr::parse_replay(&bytes, &file_name, Some(PatchData::bundled())).map_err(|source| {
        IngestError::Replay {
            path: path.to_path_buf(),
            source,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::time::Duration;

    fn touch(path: &Path, secs: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = File::create(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    #[test]
    fn scans_newest_first_within_depth() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(&root.join("old.grbr"), 1_000);
        touch(&root.join("b.grbr"), 2_000);
        touch(&root.join("a.GRBR"), 2_000);
        touch(&root.join("user/match/new.grbr"), 3_000);
        touch(&root.join("1/2/3/deepest.grbr"), 500);
        touch(&root.join("1/2/3/4/too-deep.grbr"), 9_000);
        touch(&root.join("tactibellum-board-r7.grbr"), 9_000);
        touch(&root.join("Player.log"), 9_000);
        touch(&root.join("notes.grbr.txt"), 9_000);
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("loop")).unwrap();

        let names: Vec<_> = scan_replays(root)
            .unwrap()
            .into_iter()
            .map(|e| e.file_name)
            .collect();
        assert_eq!(
            names,
            ["new.grbr", "a.GRBR", "b.grbr", "old.grbr", "deepest.grbr"]
        );
    }

    #[test]
    fn missing_root_is_an_error() {
        assert!(matches!(
            scan_replays(Path::new("/nonexistent/tb-ingest")),
            Err(IngestError::Io { .. })
        ));
    }

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/replays/ranked-2379.grbr")
    }

    #[test]
    fn loads_fixture() {
        let snapshot = load_replay(&fixture()).unwrap();
        assert!(!snapshot.rounds.is_empty());
    }

    #[test]
    fn rejects_oversized_file_before_reading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.grbr");
        File::create(&path)
            .unwrap()
            .set_len(tb_grbr::MAX_REPLAY_BYTES as u64 + 1)
            .unwrap();
        assert!(matches!(
            load_replay(&path),
            Err(IngestError::TooLarge { .. })
        ));
    }

    #[test]
    fn invalid_replay_is_a_parse_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.grbr");
        fs::write(&path, b"not a replay").unwrap();
        assert!(matches!(
            load_replay(&path),
            Err(IngestError::Replay { .. })
        ));
    }
}
