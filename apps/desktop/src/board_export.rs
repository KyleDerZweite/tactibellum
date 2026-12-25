//! Writes a board as a new replay file, after an explicit click. Existing files stay untouched.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use tauri::Manager;
use tb_domain::{RoundSnapshot, msg};

/// Highest number tried for one round before giving up.
const MAX_COPIES: u32 = 999;

fn write_new(folder: &Path, round: u32, bytes: &[u8]) -> Result<PathBuf, String> {
    for copy in 1..=MAX_COPIES {
        let name = format!("{}r{round}-{copy}.grbr", tb_grbr::BOARD_FILE_PREFIX);
        let path = folder.join(name);
        // `create_new` fails on any existing entry, symlinks included.
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(msg!("The file could not be written to this folder.").into()),
        };
        if file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .is_err()
        {
            drop(file);
            // Only the incomplete file created above.
            let _ = std::fs::remove_file(&path);
            return Err(msg!("The file could not be written to this folder.").into());
        }
        return Ok(path);
    }
    Err(msg!("This folder already holds too many exported boards.").into())
}

/// Saves the board to the game's replay folder when one is given, otherwise to Downloads.
/// Returns the path of the new file.
#[tauri::command]
pub(crate) async fn export_board(
    round: RoundSnapshot,
    blue: String,
    red: String,
    map_id: Option<i32>,
    replays_dir: Option<String>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let folder = match replays_dir {
            Some(folder) => PathBuf::from(folder),
            None => app
                .path()
                .download_dir()
                .map_err(|_| msg!("The Downloads folder was not found."))?,
        };
        if !folder.is_dir() {
            return Err(msg!("The target folder does not exist.").into());
        }
        let bytes = tb_combat::board_replay(&round, &blue, &red, map_id)
            .map_err(|error| error.to_string())?;
        write_new(&folder, round.round_number, &bytes).map(|path| path.display().to_string())
    })
    .await
    .map_err(|_| msg!("The export stopped unexpectedly.").to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_export_is_a_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = write_new(dir.path(), 7, b"one").unwrap();
        let second = write_new(dir.path(), 7, b"two").unwrap();
        assert_eq!(first.file_name().unwrap(), "tactibellum-board-r7-1.grbr");
        assert_eq!(second.file_name().unwrap(), "tactibellum-board-r7-2.grbr");
        assert_eq!(std::fs::read(first).unwrap(), b"one");
        assert!(tb_ingest::scan_replays(dir.path()).unwrap().is_empty());
        assert!(write_new(&dir.path().join("missing"), 7, b"x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_symlink_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::os::unix::fs::symlink(&outside, dir.path().join("tactibellum-board-r7-1.grbr"))
            .unwrap();
        let path = write_new(dir.path(), 7, b"board").unwrap();
        assert_eq!(path.file_name().unwrap(), "tactibellum-board-r7-2.grbr");
        assert!(!outside.exists());
    }

    #[test]
    fn a_renamed_export_is_refused_as_a_match() {
        let bytes = include_bytes!("../../../fixtures/replays/2409/match-clean-2409.grbr");
        let game = tb_grbr::parse_replay(bytes, "", Some(tb_domain::PatchData::bundled())).unwrap();
        let [blue, red] = game.meta.players.as_slice() else {
            panic!("fixture is not a duel");
        };
        let file = tb_combat::board_replay(&game.rounds[1], &blue.id, &red.id, None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("match.grbr");
        std::fs::write(&path, file).unwrap();
        assert!(tb_ingest::load_replay(&path).is_err());
    }
}
