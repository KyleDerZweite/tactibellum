//! Cloud manifest fetch and local cache (`GET /v1/manifest.json`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use reqwest::Client;
use tb_protocol::{MANIFEST_VERSION, Manifest};

pub(crate) const MANIFEST_FILE: &str = "cloud-manifest.json";

pub(crate) fn cache_path(data_root: &Path) -> PathBuf {
    data_root.join(MANIFEST_FILE)
}

pub(crate) fn load_cached(data_root: &Path) -> Option<Manifest> {
    let bytes = fs::read(cache_path(data_root)).ok()?;
    let manifest: Manifest = serde_json::from_slice(&bytes).ok()?;
    (manifest.manifest_version == MANIFEST_VERSION).then_some(manifest)
}

pub(crate) fn save_cache(data_root: &Path, manifest: &Manifest) -> io::Result<()> {
    let path = cache_path(data_root);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_vec_pretty(manifest).map_err(io::Error::other)?;
    let tmp = path.with_file_name(format!(".{MANIFEST_FILE}.tmp"));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, &path)
}

pub(crate) async fn fetch(client: &Client, base_url: &str) -> Result<Manifest, String> {
    let url = format!("{base_url}/v1/manifest.json");
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!("manifest returned {}", response.status()));
    }
    let manifest: Manifest = response.json().await.map_err(|error| error.to_string())?;
    if manifest.manifest_version != MANIFEST_VERSION {
        return Err("unsupported manifest version".to_owned());
    }
    Ok(manifest)
}

/// Fetch the manifest and refresh the cache; offline starts use the cached copy.
pub(crate) async fn load_or_fetch(
    client: &Client,
    base_url: &str,
    data_root: &Path,
) -> Option<Manifest> {
    match fetch(client, base_url).await {
        Ok(manifest) => {
            let _ = save_cache(data_root, &manifest);
            Some(manifest)
        }
        Err(_) => load_cached(data_root),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use tb_protocol::Telemetry;

    fn manifest(min_build: u32) -> Manifest {
        Manifest {
            manifest_version: MANIFEST_VERSION,
            telemetry: Telemetry {
                uploads_enabled: true,
                min_build,
                tmf_version: "0.4".to_owned(),
                max_batch_size: 8,
                boards_version: Some(1),
            },
            builds: BTreeMap::new(),
        }
    }

    #[test]
    fn cached_manifest_round_trips_offline() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_cached(dir.path()).is_none());
        save_cache(dir.path(), &manifest(2409)).unwrap();
        assert_eq!(load_cached(dir.path()), Some(manifest(2409)));
    }
}
