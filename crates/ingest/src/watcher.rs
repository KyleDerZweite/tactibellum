//! Read-only `Player.log` tailing and file watching for the game data directory.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::{IngestError, MechabellumPaths};

/// Reads lines appended to a log file since the previous read.
#[derive(Debug)]
pub struct PlayerLogTailer {
    path: PathBuf,
    offset: u64,
    file_id: Option<(u64, u64)>,
    partial: Vec<u8>,
    restarted: bool,
}

impl PlayerLogTailer {
    /// Start reading from the beginning of the file.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            offset: 0,
            file_id: None,
            partial: Vec::new(),
            restarted: false,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Return complete lines appended since the last call, without line endings.
    /// An unfinished last line is kept until its `\n` arrives. A missing file
    /// yields no lines. If the file is truncated or rotated (new inode), reading
    /// restarts from offset 0 with a clean line buffer.
    pub fn read_new_lines(&mut self) -> Result<Vec<String>, IngestError> {
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(IngestError::io(&self.path, e)),
        };
        let io = |e| IngestError::io(&self.path, e);
        let meta = file.metadata().map_err(io)?;
        let len = meta.len();
        #[cfg(unix)]
        let current_id = Some((meta.dev(), meta.ino()));
        #[cfg(not(unix))]
        let current_id: Option<(u64, u64)> = None;

        let rotated = self.file_id.is_some() && self.file_id != current_id;
        if rotated || len < self.offset {
            self.restarted = true;
            self.offset = 0;
            self.partial.clear();
        }
        self.file_id = current_id;

        file.seek(SeekFrom::Start(self.offset)).map_err(io)?;
        let prev_len = self.partial.len();
        let read = match file.take(len - self.offset).read_to_end(&mut self.partial) {
            Ok(read) => read,
            Err(e) => {
                self.partial.truncate(prev_len);
                return Err(io(e));
            }
        };
        self.offset += read as u64;

        let Some(last_newline) = self.partial.iter().rposition(|&b| b == b'\n') else {
            return Ok(Vec::new());
        };
        let rest = self.partial.split_off(last_newline + 1);
        let complete = std::mem::replace(&mut self.partial, rest);
        Ok(complete[..last_newline]
            .split(|&b| b == b'\n')
            .map(|line| {
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                String::from_utf8_lossy(line).into_owned()
            })
            .collect())
    }
}

/// A change reported by [`IngestWatcher`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestEvent {
    /// A `.grbr` file was created or modified.
    ReplayChanged(PathBuf),
    /// New complete lines in `Player.log`.
    PlayerLogLines(Vec<String>),
    PlayerLogRestarted,
    Error(String),
}

/// Watches the game data directory without writing to it. Dropping the
/// watcher stops it and closes the event channel.
#[derive(Debug)]
pub struct IngestWatcher {
    _watcher: RecommendedWatcher,
}

impl IngestWatcher {
    /// Watch `paths.data_dir` recursively. Existing `Player.log` content is sent at startup.
    pub fn start(paths: &MechabellumPaths) -> Result<(Self, Receiver<IngestEvent>), IngestError> {
        let (tx, rx) = channel();
        let data_dir = fs::canonicalize(&paths.data_dir).unwrap_or_else(|_| paths.data_dir.clone());
        let player_log = data_dir.join(
            paths
                .player_log
                .file_name()
                .unwrap_or_else(|| std::ffi::OsStr::new("Player.log")),
        );
        let tailer = Arc::new(Mutex::new(PlayerLogTailer::new(&player_log)));
        let event_tailer = Arc::clone(&tailer);
        let watched_log = player_log.clone();
        let event_tx = tx.clone();
        let mut watcher =
            notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
                handle(result, &watched_log, &event_tailer, &event_tx);
            })?;
        let mut initial_reader = tailer.lock().expect("watcher tailer lock");
        watcher.watch(&data_dir, RecursiveMode::Recursive)?;
        if let Some(replays) = &paths.replays_dir {
            let replays = fs::canonicalize(replays).unwrap_or_else(|_| replays.clone());
            if !replays.starts_with(&data_dir) {
                watcher.watch(&replays, RecursiveMode::Recursive)?;
            }
        }
        send_log_lines(&mut initial_reader, &tx);
        Ok((Self { _watcher: watcher }, rx))
    }
}

fn handle(
    result: notify::Result<notify::Event>,
    player_log: &Path,
    tailer: &Mutex<PlayerLogTailer>,
    tx: &Sender<IngestEvent>,
) {
    let event = match result {
        Ok(event) => event,
        Err(e) => {
            let _ = tx.send(IngestEvent::Error(e.to_string()));
            return;
        }
    };
    if !matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_)) {
        return;
    }
    let mut log_changed = false;
    for path in &event.paths {
        if path == player_log {
            log_changed = true;
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("grbr"))
            && fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file())
        {
            let _ = tx.send(IngestEvent::ReplayChanged(path.clone()));
        }
    }
    if log_changed {
        send_log_lines(&mut tailer.lock().expect("watcher tailer lock"), tx);
    }
}

fn send_log_lines(tailer: &mut PlayerLogTailer, tx: &Sender<IngestEvent>) {
    let result = tailer.read_new_lines();
    if std::mem::take(&mut tailer.restarted) {
        let _ = tx.send(IngestEvent::PlayerLogRestarted);
    }
    let event = match result {
        Ok(lines) if lines.is_empty() => return,
        Ok(lines) => IngestEvent::PlayerLogLines(lines),
        Err(e) => IngestEvent::Error(e.to_string()),
    };
    let _ = tx.send(event);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::time::Duration;

    fn append(path: &Path, text: &str) {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }

    #[test]
    fn tails_incremental_and_partial_lines() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Player.log");
        let mut tailer = PlayerLogTailer::new(&log);
        assert!(tailer.read_new_lines().unwrap().is_empty());

        append(&log, "one\r\ntw");
        assert_eq!(tailer.read_new_lines().unwrap(), ["one"]);
        append(&log, "o\nthree");
        assert_eq!(tailer.read_new_lines().unwrap(), ["two"]);
        assert!(tailer.read_new_lines().unwrap().is_empty());
        append(&log, "\n\nfour\n");
        assert_eq!(tailer.read_new_lines().unwrap(), ["three", "", "four"]);
        assert_eq!(tailer.offset(), fs::metadata(&log).unwrap().len());
    }

    #[test]
    fn invalid_utf8_is_lossy() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Player.log");
        fs::write(&log, b"ok \xff\n").unwrap();
        assert_eq!(
            PlayerLogTailer::new(&log).read_new_lines().unwrap(),
            ["ok \u{fffd}"]
        );
    }

    #[test]
    fn restarts_after_truncation() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Player.log");
        fs::write(&log, "first session line\npartial").unwrap();
        let mut tailer = PlayerLogTailer::new(&log);
        assert_eq!(tailer.read_new_lines().unwrap(), ["first session line"]);

        fs::write(&log, "new\n").unwrap();
        assert_eq!(tailer.read_new_lines().unwrap(), ["new"]);
        assert_eq!(tailer.offset(), 4);
    }

    #[cfg(unix)]
    #[test]
    fn restarts_after_rotation_even_when_longer() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("Player.log");
        fs::write(&log, "short\npartial").unwrap();
        let mut tailer = PlayerLogTailer::new(&log);
        assert_eq!(tailer.read_new_lines().unwrap(), ["short"]);

        fs::rename(&log, dir.path().join("Player-prev.log")).unwrap();
        fs::write(&log, "a much longer second session line\n").unwrap();
        assert_eq!(
            tailer.read_new_lines().unwrap(),
            ["a much longer second session line"]
        );
    }

    #[test]
    fn watcher_sends_the_log_written_before_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().to_path_buf();
        let paths = MechabellumPaths {
            player_log: data_dir.join("Player.log"),
            replays_dir: None,
            data_dir,
            source: crate::DiscoverySource::Override,
        };
        append(&paths.player_log, "login\n");
        let (_watcher, rx) = IngestWatcher::start(&paths).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            IngestEvent::PlayerLogLines(vec!["login".to_owned()])
        );
    }

    #[test]
    fn watcher_reports_replays_and_log_lines() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().to_path_buf();
        let paths = MechabellumPaths {
            player_log: data_dir.join("Player.log"),
            replays_dir: None,
            data_dir,
            source: crate::DiscoverySource::Override,
        };
        let (_watcher, rx) = IngestWatcher::start(&paths).unwrap();
        append(&paths.player_log, "hello\n");
        fs::write(paths.data_dir.join("m.grbr"), b"x").unwrap();

        let mut saw_lines = false;
        let mut saw_replay = false;
        while let Ok(event) = rx.recv_timeout(Duration::from_secs(5)) {
            match event {
                IngestEvent::PlayerLogLines(lines) => {
                    assert_eq!(lines, ["hello"]);
                    saw_lines = true;
                }
                IngestEvent::ReplayChanged(path) => {
                    assert!(path.ends_with("m.grbr"));
                    saw_replay = true;
                }
                IngestEvent::Error(e) => panic!("{e}"),
                IngestEvent::PlayerLogRestarted => panic!("unexpected log restart"),
            }
            if saw_lines && saw_replay {
                break;
            }
        }
        assert!(saw_lines && saw_replay);
    }
}
