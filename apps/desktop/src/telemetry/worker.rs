//! Anonymized upload worker: inspect, project, compress, batch and POST.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Client;
use tb_protocol::{
    ContributePayload, ContributeRequest, ContributeResponse, MANIFEST_VERSION, Manifest,
    TMF_VERSION, canonical_match_hash,
};

use super::ledger::UploadLedger;
use super::manifest;

const ZSTD_LEVEL: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncOutcome {
    SkippedOptIn,
    Offline,
    Disabled,
    Idle,
    Synced,
}

struct Candidate {
    bytes: Vec<u8>,
    legacy_hash: [u8; 32],
    build: u32,
    hash: [u8; 32],
}

pub(crate) fn build_client() -> Option<Client> {
    Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(30))
        .user_agent(concat!("Tactibellum/", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()
}

pub(crate) fn uploads_allowed(manifest: &Manifest) -> bool {
    manifest.manifest_version == MANIFEST_VERSION
        && manifest.telemetry.uploads_enabled
        && manifest.telemetry.tmf_version == TMF_VERSION
        && manifest.telemetry.max_batch_size > 0
}

fn read_replay(path: &Path) -> Option<Vec<u8>> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > tb_grbr::MAX_REPLAY_BYTES as u64 {
        return None;
    }
    fs::read(path).ok()
}

fn legacy_hash(raw: &tb_grbr::RawReplay) -> Option<[u8; 32]> {
    let mut perspectives: Vec<Vec<u8>> = raw
        .players
        .iter()
        .map(serde_json::to_vec)
        .collect::<Result<_, _>>()
        .ok()?;
    if perspectives.len() < 2 {
        return None;
    }
    perspectives.sort();
    if perspectives.len() == 2 {
        return Some(canonical_match_hash(&perspectives[0], &perspectives[1]));
    }
    let middle = perspectives.len() / 2;
    Some(canonical_match_hash(
        &perspectives[..middle].concat(),
        &perspectives[middle..].concat(),
    ))
}

fn inspect_replay(path: &Path) -> Option<Candidate> {
    let bytes = read_replay(path)?;
    let doc = tb_grbr::ReplayDocument::parse(&bytes).ok()?;
    let build = u32::try_from(doc.format().build()).ok()?;
    let info = doc.root().child("BattleInfo")?;
    let seeds = doc
        .players()
        .map(|p| p.field("seed")?.parse().ok())
        .collect::<Option<Vec<i64>>>()?;
    let hash = tb_protocol::contribution_id(
        build,
        info.field("BattleID")?,
        info.field("SystemSeed")?.parse().ok()?,
        &seeds,
    );
    let legacy_hash = legacy_hash(&doc.into_normalized("").ok()?)?;
    Some(Candidate {
        build,
        hash,
        legacy_hash,
        bytes,
    })
}

fn encode_replay(bytes: Vec<u8>, hash: [u8; 32]) -> Option<ContributePayload> {
    let (build, projected) = tb_tmf::upload_replay(&bytes, hash).ok()?;
    let build = u32::try_from(build).ok()?;
    let archive = tb_tmf::encode_upload_archive(&projected).ok()?;
    let zstd_payload = zstd::stream::encode_all(archive.as_slice(), ZSTD_LEVEL).ok()?;
    Some(ContributePayload {
        game_build: build,
        dedupe_hash: hash,
        zstd_payload,
    })
}

async fn flush_batch(
    client: &Client,
    base_url: &str,
    tmf_version: &str,
    payloads: Vec<ContributePayload>,
    hashes: &[[u8; 32]],
    ledger: &mut UploadLedger,
    ledger_path: &Path,
) -> bool {
    let payload_count = payloads.len();
    let request = ContributeRequest {
        tmf_version: tmf_version.to_owned(),
        payloads,
    };
    let response = match client
        .post(format!("{base_url}/v1/contribute"))
        .json(&request)
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => response,
        _ => {
            ledger.set_status("offline");
            let _ = ledger.save(ledger_path);
            return false;
        }
    };
    let body = response.bytes().await.unwrap_or_default();
    let parsed = if body.is_empty() {
        None
    } else {
        serde_json::from_slice::<ContributeResponse>(&body).ok()
    };
    let accepted = parsed.map_or(payload_count, |response| response.accepted);
    ledger.record_success(hashes, accepted);
    let _ = ledger.save(ledger_path);
    true
}

/// Fetch the manifest and upload new, eligible replays if opt-in is active.
pub(crate) async fn sync_if_enabled(
    client: &Client,
    base_url: &str,
    data_root: &Path,
    scan_root: &Path,
    opt_in: bool,
) -> SyncOutcome {
    if !opt_in {
        return SyncOutcome::SkippedOptIn;
    }
    let Some(manifest) = manifest::load_or_fetch(client, base_url, data_root).await else {
        return SyncOutcome::Offline;
    };
    super::models::sync_models(client, data_root, &manifest).await;
    if !uploads_allowed(&manifest) {
        return SyncOutcome::Disabled;
    }
    let root = scan_root.to_path_buf();
    let replay_paths: Vec<PathBuf> = match tauri::async_runtime::spawn_blocking(move || {
        tb_ingest::scan_replays(&root)
            .map(|entries| entries.into_iter().map(|entry| entry.path).collect())
    })
    .await
    {
        Ok(Ok(paths)) => paths,
        _ => return SyncOutcome::Offline,
    };

    let min_build = manifest.telemetry.min_build;
    let max_batch = usize::try_from(manifest.telemetry.max_batch_size)
        .unwrap_or(usize::MAX)
        .max(1);
    let tmf_version = manifest.telemetry.tmf_version;
    let ledger_path = UploadLedger::path(data_root);
    let mut ledger = UploadLedger::load(&ledger_path);
    let mut seen_this_run = BTreeSet::new();
    let mut batch = Vec::new();
    let mut batch_hashes = Vec::new();
    let mut outcome = SyncOutcome::Idle;

    for path in replay_paths {
        let inspect_path = path.clone();
        let candidate =
            match tauri::async_runtime::spawn_blocking(move || inspect_replay(&inspect_path)).await
            {
                Ok(candidate) => candidate,
                Err(_) => continue,
            };
        let Some(candidate) = candidate else {
            continue;
        };
        if candidate.build < min_build
            || ledger.is_uploaded(&candidate.hash)
            || ledger.is_uploaded(&candidate.legacy_hash)
            || seen_this_run.contains(&candidate.hash)
        {
            continue;
        }
        let bytes = candidate.bytes;
        let hash = candidate.hash;
        let payload =
            match tauri::async_runtime::spawn_blocking(move || encode_replay(bytes, hash)).await {
                Ok(payload) => payload,
                Err(_) => continue,
            };
        let Some(payload) = payload else {
            continue;
        };
        seen_this_run.insert(candidate.hash);
        batch_hashes.push(candidate.hash);
        batch.push(payload);
        if batch.len() >= max_batch {
            if flush_batch(
                client,
                base_url,
                &tmf_version,
                std::mem::take(&mut batch),
                &batch_hashes,
                &mut ledger,
                &ledger_path,
            )
            .await
            {
                outcome = SyncOutcome::Synced;
                batch_hashes.clear();
            } else {
                return SyncOutcome::Offline;
            }
        }
    }

    if !batch.is_empty() {
        if flush_batch(
            client,
            base_url,
            &tmf_version,
            batch,
            &batch_hashes,
            &mut ledger,
            &ledger_path,
        )
        .await
        {
            outcome = SyncOutcome::Synced;
        } else {
            return SyncOutcome::Offline;
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::test_support::{
        MockResponse, MockServer, RecordedRequest, zip_names, zstd_decode,
    };
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tb_protocol::{ContributeRequest, Telemetry};

    static RUNTIME_GATE: Mutex<()> = Mutex::new(());

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        let _guard = RUNTIME_GATE.lock().unwrap_or_else(|e| e.into_inner());
        tauri::async_runtime::block_on(future)
    }

    fn manifest_json(min_build: u32, max_batch_size: u32, uploads_enabled: bool) -> String {
        serde_json::to_string(&serde_json::json!({
            "manifest_version": MANIFEST_VERSION,
            "telemetry": {
                "uploads_enabled": uploads_enabled,
                "min_build": min_build,
                "tmf_version": TMF_VERSION,
                "max_batch_size": max_batch_size,
            },
            "builds": {}
        }))
        .unwrap()
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/replays")
            .join(name)
    }

    fn copy_fixture(dir: &Path, fixture_name: &str, target_name: &str) {
        fs::copy(fixture(fixture_name), dir.join(target_name)).unwrap();
    }

    fn client() -> Client {
        build_client().unwrap()
    }

    #[test]
    fn default_opt_in_false_makes_no_requests() {
        let server = MockServer::start(|_| MockResponse::json(200, "{}"));
        let data = tempfile::tempdir().unwrap();
        let replays = tempfile::tempdir().unwrap();
        copy_fixture(
            replays.path(),
            "2409/match-clean-2409.grbr",
            "match-clean-2409.grbr",
        );
        let outcome = block_on(sync_if_enabled(
            &client(),
            &server.base_url(),
            data.path(),
            replays.path(),
            false,
        ));
        assert_eq!(outcome, SyncOutcome::SkippedOptIn);
        assert!(server.requests().is_empty());
        assert_eq!(
            UploadLedger::load(&UploadLedger::path(data.path())).contributed_matches,
            0
        );
    }

    #[test]
    fn canonical_hash_is_perspective_invariant_for_replay_records() {
        let bytes = fs::read(fixture("ranked-2379.grbr")).unwrap();
        let raw = tb_grbr::parse_raw_replay(&bytes, "").unwrap();
        let forward = legacy_hash(&raw).unwrap();
        let mut reversed = raw.clone();
        reversed.players.reverse();
        let reverse = legacy_hash(&reversed).unwrap();
        assert_eq!(forward, reverse);
    }

    #[test]
    fn contribution_ignores_source_extensions_and_player_names() {
        let path = fixture("ranked-2379.grbr");
        let before = inspect_replay(&path).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let edited = dir.path().join("edited.grbr");
        let xml = fs::read_to_string(path)
            .unwrap()
            .replace("Player A", "Different")
            .replace("</BattleRecord>", "<future>new</future></BattleRecord>");
        fs::write(&edited, xml).unwrap();
        assert_eq!(before.hash, inspect_replay(&edited).unwrap().hash);
    }

    #[test]
    fn cached_manifest_is_used_when_network_fetch_fails() {
        let server = MockServer::start(|request| match request.path.as_str() {
            "/v1/manifest.json" => MockResponse::json(500, "{}"),
            "/v1/contribute" => MockResponse::json(202, r#"{"accepted":1,"duplicates":0}"#),
            _ => MockResponse::json(404, "{}"),
        });
        let data = tempfile::tempdir().unwrap();
        let replays = tempfile::tempdir().unwrap();
        copy_fixture(replays.path(), "ranked-2379.grbr", "ranked-2379.grbr");
        let cached: Manifest = serde_json::from_str(&manifest_json(2379, 8, true)).unwrap();
        manifest::save_cache(data.path(), &cached).unwrap();
        let outcome = block_on(sync_if_enabled(
            &client(),
            &server.base_url(),
            data.path(),
            replays.path(),
            true,
        ));
        assert_eq!(outcome, SyncOutcome::Synced);
        let posts = server
            .requests()
            .into_iter()
            .filter(|request| request.method == "POST")
            .count();
        assert_eq!(posts, 1);
    }

    #[test]
    fn manifest_fetch_uploads_once_and_dedupes_on_next_run() {
        let post_count = std::sync::Arc::new(AtomicUsize::new(0));
        let server_post_count = std::sync::Arc::clone(&post_count);
        let server = MockServer::start(move |request| match request.path.as_str() {
            "/v1/manifest.json" => MockResponse::json(200, &manifest_json(2379, 8, true)),
            "/v1/contribute" => {
                server_post_count.fetch_add(1, Ordering::SeqCst);
                MockResponse::json(202, r#"{"accepted":1,"duplicates":0}"#)
            }
            _ => MockResponse::json(404, "{}"),
        });
        let data = tempfile::tempdir().unwrap();
        let replays = tempfile::tempdir().unwrap();
        copy_fixture(replays.path(), "ranked-2379.grbr", "ranked-2379.grbr");
        let outcome = block_on(sync_if_enabled(
            &client(),
            &server.base_url(),
            data.path(),
            replays.path(),
            true,
        ));
        assert_eq!(outcome, SyncOutcome::Synced);

        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].path, "/v1/manifest.json");
        assert_eq!(requests[1].method, "POST");
        assert_eq!(requests[1].path, "/v1/contribute");
        let request: ContributeRequest = serde_json::from_slice(&requests[1].body).unwrap();
        assert_eq!(request.tmf_version, "0.4");
        assert_eq!(request.payloads.len(), 1);
        assert_eq!(request.payloads[0].game_build, 2379);
        let archive = zstd_decode(&request.payloads[0].zstd_payload);
        let names = zip_names(&archive);
        assert!(names.contains(&"match_meta.parquet".to_owned()));
        assert!(!names.iter().any(|name| name.contains("raw_extensions")));

        let ledger_path = UploadLedger::path(data.path());
        let ledger = UploadLedger::load(&ledger_path);
        assert_eq!(ledger.contributed_matches, 1);
        assert!(ledger.is_uploaded(&request.payloads[0].dedupe_hash));
        assert!(manifest::load_cached(data.path()).is_some());

        // A second run fetches the manifest again but never re-uploads the hash.
        let second = block_on(sync_if_enabled(
            &client(),
            &server.base_url(),
            data.path(),
            replays.path(),
            true,
        ));
        assert_eq!(second, SyncOutcome::Idle);
        assert_eq!(post_count.load(Ordering::SeqCst), 1);
        assert_eq!(UploadLedger::load(&ledger_path).contributed_matches, 1);
    }

    #[test]
    fn build_filter_skips_below_min_build_and_accepts_2409() {
        let server = MockServer::start(|request| match request.path.as_str() {
            "/v1/manifest.json" => MockResponse::json(200, &manifest_json(2409, 8, true)),
            "/v1/contribute" => MockResponse::json(202, r#"{"accepted":1,"duplicates":0}"#),
            _ => MockResponse::json(404, "{}"),
        });
        let data = tempfile::tempdir().unwrap();
        let replays = tempfile::tempdir().unwrap();
        copy_fixture(replays.path(), "ranked-2379.grbr", "old-2379.grbr");
        copy_fixture(
            replays.path(),
            "2409/match-clean-2409.grbr",
            "new-2409.grbr",
        );
        let outcome = block_on(sync_if_enabled(
            &client(),
            &server.base_url(),
            data.path(),
            replays.path(),
            true,
        ));
        assert_eq!(outcome, SyncOutcome::Synced);
        let requests = server.requests();
        let posts: Vec<&RecordedRequest> = requests
            .iter()
            .filter(|request| request.method == "POST")
            .collect();
        assert_eq!(posts.len(), 1);
        let request: ContributeRequest = serde_json::from_slice(&posts[0].body).unwrap();
        assert_eq!(request.payloads.len(), 1);
        assert_eq!(request.payloads[0].game_build, 2409);
    }

    #[test]
    fn batch_size_splits_uploads_into_multiple_requests() {
        let server = MockServer::start(|request| match request.path.as_str() {
            "/v1/manifest.json" => MockResponse::json(200, &manifest_json(2379, 1, true)),
            "/v1/contribute" => MockResponse::json(202, r#"{"accepted":1,"duplicates":0}"#),
            _ => MockResponse::json(404, "{}"),
        });
        let data = tempfile::tempdir().unwrap();
        let replays = tempfile::tempdir().unwrap();
        copy_fixture(replays.path(), "ranked-2379.grbr", "a.grbr");
        copy_fixture(replays.path(), "draw-final-2379.grbr", "b.grbr");
        let outcome = block_on(sync_if_enabled(
            &client(),
            &server.base_url(),
            data.path(),
            replays.path(),
            true,
        ));
        assert_eq!(outcome, SyncOutcome::Synced);
        let requests = server.requests();
        let posts: Vec<&RecordedRequest> = requests
            .iter()
            .filter(|request| request.method == "POST")
            .collect();
        assert_eq!(posts.len(), 2);
        for post in posts {
            let request: ContributeRequest = serde_json::from_slice(&post.body).unwrap();
            assert_eq!(request.payloads.len(), 1);
        }
        assert_eq!(
            UploadLedger::load(&UploadLedger::path(data.path())).contributed_matches,
            2
        );
    }

    #[test]
    fn server_503_leaves_uploads_pending_for_the_next_run() {
        let attempts = AtomicUsize::new(0);
        let server = MockServer::start(move |request| match request.path.as_str() {
            "/v1/manifest.json" => MockResponse::json(200, &manifest_json(2379, 8, true)),
            "/v1/contribute" => {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    MockResponse::json(503, r#"{"error":"unavailable"}"#)
                } else {
                    MockResponse::json(202, r#"{"accepted":1,"duplicates":0}"#)
                }
            }
            _ => MockResponse::json(404, "{}"),
        });
        let data = tempfile::tempdir().unwrap();
        let replays = tempfile::tempdir().unwrap();
        copy_fixture(replays.path(), "ranked-2379.grbr", "ranked-2379.grbr");
        let first = block_on(sync_if_enabled(
            &client(),
            &server.base_url(),
            data.path(),
            replays.path(),
            true,
        ));
        assert_eq!(first, SyncOutcome::Offline);
        let ledger_path = UploadLedger::path(data.path());
        let ledger = UploadLedger::load(&ledger_path);
        assert_eq!(ledger.contributed_matches, 0);
        assert!(ledger.uploaded_hashes.is_empty());

        let second = block_on(sync_if_enabled(
            &client(),
            &server.base_url(),
            data.path(),
            replays.path(),
            true,
        ));
        assert_eq!(second, SyncOutcome::Synced);
        assert_eq!(UploadLedger::load(&ledger_path).contributed_matches, 1);
    }

    #[test]
    fn disabled_manifest_never_posts() {
        let server = MockServer::start(|request| match request.path.as_str() {
            "/v1/manifest.json" => MockResponse::json(200, &manifest_json(2379, 8, false)),
            _ => MockResponse::json(202, r#"{"accepted":1,"duplicates":0}"#),
        });
        let data = tempfile::tempdir().unwrap();
        let replays = tempfile::tempdir().unwrap();
        copy_fixture(replays.path(), "ranked-2379.grbr", "ranked-2379.grbr");
        let outcome = block_on(sync_if_enabled(
            &client(),
            &server.base_url(),
            data.path(),
            replays.path(),
            true,
        ));
        assert_eq!(outcome, SyncOutcome::Disabled);
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, "GET");
    }

    #[test]
    fn manifests_with_incompatible_defaults_are_rejected() {
        let mut manifest = Manifest {
            manifest_version: MANIFEST_VERSION,
            telemetry: Telemetry {
                uploads_enabled: true,
                min_build: 2386,
                tmf_version: TMF_VERSION.to_owned(),
                max_batch_size: 8,
            },
            builds: BTreeMap::new(),
        };
        assert!(uploads_allowed(&manifest));
        manifest.telemetry.tmf_version = "9.9".to_owned();
        assert!(!uploads_allowed(&manifest));
        manifest.telemetry.tmf_version = TMF_VERSION.to_owned();
        manifest.telemetry.max_batch_size = 0;
        assert!(!uploads_allowed(&manifest));
    }
}
