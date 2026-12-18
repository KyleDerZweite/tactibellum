//! Local telemetry ledger: uploaded canonical hashes and contribution counter.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub(crate) const LEDGER_FILE: &str = "telemetry-state.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UploadLedger {
    #[serde(default)]
    pub uploaded_hashes: BTreeSet<String>,
    #[serde(default)]
    pub contributed_matches: u64,
    #[serde(default)]
    pub last_sync_status: Option<String>,
    #[serde(default)]
    pub last_sync_unix: Option<u64>,
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

impl UploadLedger {
    pub(crate) fn path(data_root: &Path) -> PathBuf {
        data_root.join(LEDGER_FILE)
    }

    /// Load persisted state; missing or corrupt files fall back to defaults.
    pub(crate) fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Write state atomically next to its final location.
    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let data = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(LEDGER_FILE);
        let tmp = path.with_file_name(format!(".{name}.tmp"));
        fs::write(&tmp, data)?;
        fs::rename(&tmp, path)
    }

    pub(crate) fn is_uploaded(&self, hash: &[u8; 32]) -> bool {
        self.uploaded_hashes.contains(&hex::encode(hash))
    }

    pub(crate) fn record_success(&mut self, hashes: &[[u8; 32]], accepted: usize) {
        for hash in hashes {
            self.uploaded_hashes.insert(hex::encode(hash));
        }
        self.contributed_matches = self
            .contributed_matches
            .saturating_add(u64::try_from(accepted).unwrap_or(u64::MAX));
        self.last_sync_status = Some("synced".to_owned());
        self.last_sync_unix = Some(now_unix());
    }

    pub(crate) fn set_status(&mut self, status: &str) {
        self.last_sync_status = Some(status.to_owned());
        self.last_sync_unix = Some(now_unix());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ledger_round_trips_hashes_and_counter() {
        let dir = tempfile::tempdir().unwrap();
        let path = UploadLedger::path(dir.path());
        let mut ledger = UploadLedger::load(&path);
        assert!(!ledger.is_uploaded(&[7; 32]));
        assert_eq!(ledger.contributed_matches, 0);

        ledger.record_success(&[[7; 32]], 1);
        assert!(ledger.is_uploaded(&[7; 32]));
        ledger.save(&path).unwrap();

        let restored = UploadLedger::load(&path);
        assert_eq!(restored.contributed_matches, 1);
        assert!(restored.is_uploaded(&[7; 32]));
        assert_eq!(restored.last_sync_status.as_deref(), Some("synced"));
    }

    #[test]
    fn corrupt_ledger_falls_back_to_empty_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = UploadLedger::path(dir.path());
        fs::write(&path, b"not json").unwrap();
        let ledger = UploadLedger::load(&path);
        assert_eq!(ledger, UploadLedger::default());
    }
}
