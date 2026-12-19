//! Verified surrogate ONNX model downloader, cache and runtime state.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use reqwest::Client;
use sha2::{Digest, Sha256};
use tb_protocol::{Manifest, ModelAsset};
use tb_surrogate::{SUPPORTED_ABI_VERSION, SurrogateModel, SurrogateModelInfo};

use super::manifest;

pub(crate) const MODELS_DIR: &str = "models";
const MAX_MODEL_BYTES: u64 = 64 * 1024 * 1024;
const SHA256_PREFIX_LEN: usize = 12;

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

fn sanitize_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(['-', '.']);
    if trimmed.is_empty() {
        "model".to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub(crate) fn model_cache_path(data_root: &Path, asset: &ModelAsset) -> PathBuf {
    let prefix: String = asset
        .sha256
        .chars()
        .take(SHA256_PREFIX_LEN)
        .collect::<String>()
        .to_ascii_lowercase();
    data_root
        .join(MODELS_DIR)
        .join(format!("{}-{prefix}.onnx", sanitize_id(&asset.id)))
}

pub(crate) fn verify_bytes_sha256(bytes: &[u8], expected_hex: &str) -> bool {
    if !is_valid_sha256_hex(expected_hex) {
        return false;
    }
    let actual = hex::encode(Sha256::digest(bytes));
    actual.eq_ignore_ascii_case(expected_hex)
}

pub(crate) fn verify_file_sha256(path: &Path, expected_hex: &str) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    verify_bytes_sha256(&bytes, expected_hex)
}

/// Return the surrogate asset for `build` only when ABI version and checksum format are supported.
pub(crate) fn eligible_surrogate(manifest: &Manifest, build: u32) -> Option<&ModelAsset> {
    let asset = manifest
        .builds
        .get(&build)?
        .models
        .as_ref()?
        .surrogate
        .as_ref()?;
    if asset.abi_version > SUPPORTED_ABI_VERSION || !is_valid_sha256_hex(&asset.sha256) {
        return None;
    }
    Some(asset)
}

/// Ensure the manifest's surrogate model is present in the local cache with a verified SHA-256.
///
/// Offline-first: returns the cached path immediately if it already verifies.
pub(crate) async fn ensure_surrogate_cached(
    client: &Client,
    data_root: &Path,
    asset: &ModelAsset,
) -> Result<PathBuf, String> {
    if asset.abi_version > SUPPORTED_ABI_VERSION {
        return Err(format!(
            "unsupported surrogate ABI version {}",
            asset.abi_version
        ));
    }
    if !is_valid_sha256_hex(&asset.sha256) {
        return Err("invalid surrogate SHA-256 in manifest".to_owned());
    }
    let target = model_cache_path(data_root, asset);
    if target.is_file() && verify_file_sha256(&target, &asset.sha256) {
        return Ok(target);
    }

    let response = client
        .get(&asset.url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("model download returned {}", response.status()));
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_MODEL_BYTES)
    {
        return Err("model exceeds maximum allowed size".to_owned());
    }
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_MODEL_BYTES {
        return Err("model exceeds maximum allowed size".to_owned());
    }
    if !verify_bytes_sha256(&bytes, &asset.sha256) {
        return Err("model SHA-256 verification failed".to_owned());
    }

    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = target.with_extension("onnx.tmp");
    fs::write(&tmp, &bytes).map_err(|e| e.to_string())?;
    if let Err(error) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(error.to_string());
    }
    Ok(target)
}

/// Download any eligible surrogate model referenced by `manifest` that is not yet cached.
pub(crate) async fn sync_models(client: &Client, data_root: &Path, manifest: &Manifest) {
    for (&build, assets) in &manifest.builds {
        let Some(asset) = assets
            .models
            .as_ref()
            .and_then(|models| models.surrogate.as_ref())
        else {
            continue;
        };
        if asset.abi_version > SUPPORTED_ABI_VERSION || !is_valid_sha256_hex(&asset.sha256) {
            continue;
        }
        let _ = build;
        let _ = ensure_surrogate_cached(client, data_root, asset).await;
    }
}

#[derive(Default)]
pub(crate) struct SurrogateState {
    detected_build: Mutex<Option<u32>>,
    loaded: Mutex<Option<(u32, String, Arc<SurrogateModel>)>>,
}

impl fmt::Debug for SurrogateState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SurrogateState").finish_non_exhaustive()
    }
}

impl SurrogateState {
    pub(crate) fn set_detected_build(&self, build: Option<u32>) {
        *self
            .detected_build
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = build;
    }

    pub(crate) fn detected_build(&self) -> Option<u32> {
        *self
            .detected_build
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Resolve and load a verified cached surrogate model for `build`.
    /// Returns `None` if no compatible model is present in the manifest/cache.
    pub(crate) fn load_for_build(
        &self,
        data_root: &Path,
        build: u32,
    ) -> Option<Arc<SurrogateModel>> {
        let manifest = manifest::load_cached(data_root)?;
        let asset = eligible_surrogate(&manifest, build)?;
        let key = format!("{}:{}", asset.id, asset.sha256.to_ascii_lowercase());
        if let Some((loaded_build, loaded_key, model)) = self
            .loaded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            && *loaded_build == build
            && *loaded_key == key
        {
            return Some(Arc::clone(model));
        }

        let path = model_cache_path(data_root, asset);
        if !path.is_file() || !verify_file_sha256(&path, &asset.sha256) {
            return None;
        }
        let info = SurrogateModelInfo {
            id: asset.id.clone(),
            abi_version: asset.abi_version,
            reported_accuracy: asset.reported_accuracy,
        };
        let model = Arc::new(SurrogateModel::load_file(&path, info).ok()?);
        *self
            .loaded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) =
            Some((build, key, Arc::clone(&model)));
        Some(model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::test_support::{MockResponse, MockServer};
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use tb_protocol::{BuildAssets, MANIFEST_VERSION, ModelAssets, TMF_VERSION, Telemetry};

    static RUNTIME_GATE: Mutex<()> = Mutex::new(());

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        let _guard = RUNTIME_GATE.lock().unwrap_or_else(|e| e.into_inner());
        tauri::async_runtime::block_on(future)
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        hex::encode(Sha256::digest(bytes))
    }

    fn test_manifest(build: u32, asset: ModelAsset) -> Manifest {
        Manifest {
            manifest_version: MANIFEST_VERSION,
            telemetry: Telemetry {
                uploads_enabled: false,
                min_build: 2386,
                tmf_version: TMF_VERSION.to_owned(),
                max_batch_size: 8,
            },
            builds: BTreeMap::from([(
                build,
                BuildAssets {
                    stats: None,
                    models: Some(ModelAssets {
                        surrogate: Some(asset),
                        policy: None,
                    }),
                },
            )]),
        }
    }

    #[test]
    fn rejects_sha256_mismatch_and_leaves_no_cached_file() {
        let server = MockServer::start(move |_| MockResponse::json(200, "corrupted-onnx-bytes"));
        let data = tempfile::tempdir().unwrap();
        let asset = ModelAsset {
            id: "surrogate-v3-b2386".to_owned(),
            abi_version: 1,
            min_client_version: "0.1.4".to_owned(),
            url: format!("{}/surrogate.onnx", server.base_url()),
            sha256: "aa".repeat(32),
            reported_accuracy: Some(0.6669),
        };
        let client = crate::telemetry::worker::build_client().unwrap();
        let err = block_on(ensure_surrogate_cached(&client, data.path(), &asset)).unwrap_err();
        assert!(err.contains("SHA-256"), "unexpected error: {err}");
        assert!(!model_cache_path(data.path(), &asset).exists());
        assert!(
            !model_cache_path(data.path(), &asset)
                .with_extension("onnx.tmp")
                .exists()
        );
    }

    #[test]
    fn ignores_future_abi_version_and_unknown_build_2409() {
        let asset_v2 = ModelAsset {
            id: "surrogate-future".to_owned(),
            abi_version: SUPPORTED_ABI_VERSION + 1,
            min_client_version: "0.9.0".to_owned(),
            url: "https://example.invalid/future.onnx".to_owned(),
            sha256: "bb".repeat(32),
            reported_accuracy: Some(0.9),
        };
        let manifest = test_manifest(2386, asset_v2);
        assert!(eligible_surrogate(&manifest, 2386).is_none());
        assert!(eligible_surrogate(&manifest, 2409).is_none());

        let asset_v1 = ModelAsset {
            id: "surrogate-v3-b2386".to_owned(),
            abi_version: 1,
            min_client_version: "0.1.4".to_owned(),
            url: "https://example.invalid/v1.onnx".to_owned(),
            sha256: "cc".repeat(32),
            reported_accuracy: Some(0.6669),
        };
        let manifest_v1 = test_manifest(2386, asset_v1);
        assert!(eligible_surrogate(&manifest_v1, 2386).is_some());
        assert!(eligible_surrogate(&manifest_v1, 2409).is_none());
    }

    #[test]
    fn downloads_verifies_and_reuses_cached_model_offline() {
        let payload = "valid-fake-onnx-model-bytes";
        let expected_hash = sha256_hex(payload.as_bytes());
        let server = MockServer::start(move |_| MockResponse::json(200, payload));
        let data = tempfile::tempdir().unwrap();
        let asset = ModelAsset {
            id: "surrogate-v3-b2386".to_owned(),
            abi_version: 1,
            min_client_version: "0.1.4".to_owned(),
            url: format!("{}/surrogate.onnx", server.base_url()),
            sha256: expected_hash,
            reported_accuracy: Some(0.6669),
        };
        let client = crate::telemetry::worker::build_client().unwrap();
        let path = block_on(ensure_surrogate_cached(&client, data.path(), &asset)).unwrap();
        assert!(path.is_file());
        assert_eq!(server.requests().len(), 1);

        // Second call uses verified cache without any HTTP request.
        let cached = block_on(ensure_surrogate_cached(&client, data.path(), &asset)).unwrap();
        assert_eq!(cached, path);
        assert_eq!(server.requests().len(), 1);
    }
}
