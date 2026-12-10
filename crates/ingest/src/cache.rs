//! Best-effort persistence for parsed replay snapshots.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tb_domain::live::{LiveSession, MatchRatings};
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
        write_json(
            path,
            &CacheFileRef {
                patch_version: &PatchData::bundled().version,
                entries: &self.entries,
            },
        )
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
        match &self.file {
            Some(path) => write_json(path, session),
            None => Ok(()),
        }
    }
}

/// Ratings and queue types read from `Player.log` and `Player-prev.log`, kept so
/// they survive log rotation and restarts.
#[derive(Debug)]
pub struct RatingsCache {
    file: Option<PathBuf>,
    ratings: MatchRatings,
    /// Changes not yet written, so a failed write is retried on the next merge.
    dirty: bool,
}

impl RatingsCache {
    pub fn default_path() -> Option<PathBuf> {
        ReplayCache::default_path().map(|path| path.with_file_name("match-ratings.json"))
    }

    pub fn open(file: Option<PathBuf>) -> Self {
        let ratings = file.as_deref().map(read_ratings).unwrap_or_default();
        Self {
            file,
            ratings,
            dirty: false,
        }
    }

    pub fn ratings(&self) -> &MatchRatings {
        &self.ratings
    }

    /// Add new log ratings, later entries replacing earlier ones per battle and
    /// player, and save when anything changed or an earlier save failed. Entries another
    /// cache wrote to the file in the meantime are kept.
    pub fn merge(&mut self, new: &MatchRatings) -> std::io::Result<()> {
        for (battle, players) in new {
            let known = self.ratings.entry(battle.clone()).or_default();
            for (player, rating) in players {
                self.dirty |= known.insert(player.clone(), *rating) != Some(*rating);
            }
        }
        let Some(path) = self.file.as_deref().filter(|_| self.dirty) else {
            return Ok(());
        };
        for (battle, players) in read_ratings(path) {
            let known = self.ratings.entry(battle).or_default();
            for (player, rating) in players {
                known.entry(player).or_insert(rating);
            }
        }
        write_json(path, &self.ratings)?;
        self.dirty = false;
        Ok(())
    }
}

fn read_ratings(path: &Path) -> MatchRatings {
    File::open(path)
        .ok()
        .and_then(|file| serde_json::from_reader(BufReader::new(file)).ok())
        .unwrap_or_default()
}

/// Write `value` as JSON through a temporary file so readers never see a partial file.
fn write_json(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let mut tempfile = tempfile::NamedTempFile::new_in(dir)?;
    let mut writer = BufWriter::new(tempfile.as_file_mut());
    serde_json::to_writer(&mut writer, value)?;
    writer.flush()?;
    drop(writer);
    tempfile.persist(path)?;
    Ok(())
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

    #[test]
    fn ratings_survive_reopen_and_merge_new_entries() {
        use tb_domain::live::PlayerRating;

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cache/match-ratings.json");
        let rating = |mmr, is_ranked| PlayerRating {
            mmr,
            is_ranked,
            mmr_delta: None,
        };
        let mut cache = RatingsCache::open(Some(file.clone()));
        cache
            .merge(&MatchRatings::from([(
                "ranked".to_owned(),
                [("p1".to_owned(), rating(2400, true))].into(),
            )]))
            .unwrap();

        let mut cache = RatingsCache::open(Some(file.clone()));
        assert_eq!(cache.ratings()["ranked"]["p1"], rating(2400, true));
        cache
            .merge(&MatchRatings::from([
                (
                    "ranked".to_owned(),
                    [("p2".to_owned(), rating(2300, true))].into(),
                ),
                (
                    "casual".to_owned(),
                    [("p1".to_owned(), rating(2400, false))].into(),
                ),
            ]))
            .unwrap();

        let reopened = RatingsCache::open(Some(file));
        assert_eq!(reopened.ratings(), cache.ratings());
        assert_eq!(reopened.ratings()["ranked"].len(), 2);
        assert!(!reopened.ratings()["casual"]["p1"].is_ranked);
    }

    fn one_rating(battle: &str, player: &str) -> MatchRatings {
        let rating = tb_domain::live::PlayerRating {
            mmr: 2400,
            is_ranked: true,
            mmr_delta: None,
        };
        MatchRatings::from([(battle.to_owned(), [(player.to_owned(), rating)].into())])
    }

    #[test]
    fn failed_ratings_write_is_retried() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("cache");
        fs::write(&blocker, "").unwrap();
        let file = blocker.join("match-ratings.json");
        let mut cache = RatingsCache::open(Some(file.clone()));
        assert!(cache.merge(&one_rating("ranked", "p1")).is_err());
        fs::remove_file(&blocker).unwrap();
        cache.merge(&MatchRatings::new()).unwrap();
        assert_eq!(RatingsCache::open(Some(file)).ratings(), cache.ratings());
    }

    #[test]
    fn concurrent_ratings_caches_keep_each_others_entries() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("match-ratings.json");
        let mut first = RatingsCache::open(Some(file.clone()));
        let mut second = RatingsCache::open(Some(file.clone()));
        first.merge(&one_rating("a", "p1")).unwrap();
        second.merge(&one_rating("b", "p2")).unwrap();
        let saved = RatingsCache::open(Some(file));
        assert!(saved.ratings().contains_key("a") && saved.ratings().contains_key("b"));
    }

    #[test]
    fn unreadable_ratings_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("match-ratings.json");
        fs::write(&file, "not json").unwrap();
        assert!(RatingsCache::open(Some(file)).ratings().is_empty());
    }
}
