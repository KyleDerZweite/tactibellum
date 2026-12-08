//! Best-effort persistence for parsed replay snapshots.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tb_domain::live::LiveSession;
use tb_domain::{MatchSnapshot, PatchData, SCHEMA_VERSION};

use crate::{IngestError, load_replay};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ReplayStamp {
    size_bytes: u64,
    modified_unix: Duration,
}

impl ReplayStamp {
    fn read(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        if !metadata.is_file() || metadata.len() > tb_grbr::MAX_REPLAY_BYTES as u64 {
            return None;
        }
        Some(Self {
            size_bytes: metadata.len(),
            modified_unix: metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedReplay {
    stamp: ReplayStamp,
    snapshot: MatchSnapshot,
}

#[derive(Debug, Serialize, Deserialize)]
struct CacheFile {
    patch_version: String,
    entries: BTreeMap<PathBuf, CachedReplay>,
}

/// One cached snapshot per replay path. I/O failures in the cache leave replay
/// loading available.
#[derive(Debug)]
pub struct ReplayCache {
    file: Option<PathBuf>,
    entries: BTreeMap<PathBuf, CachedReplay>,
}

impl ReplayCache {
    pub fn default_path() -> Option<PathBuf> {
        let xdg = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        let root = xdg.or_else(|| {
            std::env::var_os("HOME")
                .filter(|home| !home.is_empty())
                .map(|home| PathBuf::from(home).join(".cache"))
        })?;
        Some(root.join("tactibellum/replay-cache.json"))
    }

    pub fn open(file: Option<PathBuf>) -> Self {
        let entries = file
            .as_ref()
            .and_then(|path| File::open(path).ok())
            .and_then(|file| serde_json::from_reader::<_, CacheFile>(BufReader::new(file)).ok())
            .filter(|cache| cache.patch_version == PatchData::bundled().version)
            .map(|cache| cache.entries)
            .unwrap_or_default();
        Self { file, entries }
    }

    pub fn load(&mut self, path: &Path) -> Result<MatchSnapshot, IngestError> {
        let stamp = ReplayStamp::read(path);
        if let Some(entry) = self.entries.get(path)
            && stamp.as_ref() == Some(&entry.stamp)
            && entry.snapshot.schema_version == SCHEMA_VERSION
        {
            return Ok(entry.snapshot.clone());
        }

        let snapshot = load_replay(path)?;
        if let Some(stamp) = stamp
            && ReplayStamp::read(path).as_ref() == Some(&stamp)
        {
            self.entries.insert(
                path.to_owned(),
                CachedReplay {
                    stamp,
                    snapshot: snapshot.clone(),
                },
            );
            let _ = self.persist();
        }
        Ok(snapshot)
    }

    fn persist(&self) -> std::io::Result<()> {
        #[derive(Serialize)]
        struct CacheFileRef<'a> {
            patch_version: &'a str,
            entries: &'a BTreeMap<PathBuf, CachedReplay>,
        }

        let Some(path) = &self.file else {
            return Ok(());
        };
        let dir = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir)?;
        let mut tempfile = tempfile::NamedTempFile::new_in(dir)?;
        let mut writer = BufWriter::new(tempfile.as_file_mut());
        serde_json::to_writer(
            &mut writer,
            &CacheFileRef {
                patch_version: &PatchData::bundled().version,
                entries: &self.entries,
            },
        )?;
        writer.flush()?;
        drop(writer);
        tempfile.persist(path)?;
        Ok(())
    }
}

/// Best-effort persistence for the active live match session and round buys.
#[derive(Debug)]
pub struct LiveSessionCache {
    file: Option<PathBuf>,
}

impl LiveSessionCache {
    pub fn default_path() -> Option<PathBuf> {
        ReplayCache::default_path().map(|path| path.with_file_name("live-session.json"))
    }

    pub fn open(file: Option<PathBuf>) -> Self {
        Self { file }
    }

    pub fn load(&self) -> Option<LiveSession> {
        let path = self.file.as_ref()?;
        let file = File::open(path).ok()?;
        serde_json::from_reader(BufReader::new(file)).ok()
    }

    pub fn save(&self, session: &LiveSession) -> std::io::Result<()> {
        let Some(path) = &self.file else {
            return Ok(());
        };
        let dir = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(dir)?;
        let mut tempfile = tempfile::NamedTempFile::new_in(dir)?;
        let mut writer = BufWriter::new(tempfile.as_file_mut());
        serde_json::to_writer(&mut writer, session)?;
        writer.flush()?;
        drop(writer);
        tempfile.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(dir: &Path) -> PathBuf {
        let path = dir.join("ranked.grbr");
        fs::write(
            &path,
            include_bytes!("../../../fixtures/replays/ranked-2379.grbr"),
        )
        .unwrap();
        path
    }

    fn replace_contents(path: &Path, change_size: bool, change_mtime: bool) {
        let metadata = fs::metadata(path).unwrap();
        let file = File::create(path).unwrap();
        file.set_len(metadata.len() + u64::from(change_size))
            .unwrap();
        let modified = metadata.modified().unwrap();
        file.set_modified(modified + Duration::from_secs(u64::from(change_mtime)))
            .unwrap();
    }

    #[test]
    fn hit_skips_reading_replay_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(dir.path());
        let mut cache = ReplayCache::open(None);
        let snapshot = cache.load(&path).unwrap();
        replace_contents(&path, false, false);
        assert_eq!(cache.load(&path).unwrap(), snapshot);
    }

    #[test]
    fn size_or_mtime_change_invalidates_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let mut cache = ReplayCache::open(None);
        for (size, mtime) in [(true, false), (false, true)] {
            let path = fixture(dir.path());
            cache.load(&path).unwrap();
            replace_contents(&path, size, mtime);
            assert!(matches!(cache.load(&path), Err(IngestError::Replay { .. })));
        }
    }

    #[test]
    fn reopens_snapshot_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = fixture(dir.path());
        let file = dir.path().join("cache/replay-cache.json");
        let snapshot = ReplayCache::open(Some(file.clone())).load(&path).unwrap();
        replace_contents(&path, false, false);
        assert_eq!(ReplayCache::open(Some(file)).load(&path).unwrap(), snapshot);
    }
}
