//! Anonymized upload worker: inspect, project, compress, batch and POST.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::Client;
use tb_protocol::{
    BOARDS_VERSION, ContributePayload, ContributeRequest, ContributeResponse, ContributeStatus,
    MANIFEST_VERSION, MAX_CONTRIBUTE_FIELD_BYTES, Manifest, TMF_VERSION, canonical_match_hash,
};

use super::ledger::UploadLedger;
use super::manifest;

const ZSTD_LEVEL: i32 = 3;

/// JSON size at which a batch is sent. It stays far below the server limit so that a slow
/// connection finishes a request within [`UPLOAD_TIMEOUT`].
const MAX_BATCH_JSON_BYTES: usize = 2 * 1024 * 1024;

const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncOutcome {
    /// No consent, or the user withdrew it while the sync ran.
    SkippedOptIn,
    /// The server could not be reached or refused a whole request.
    Offline,
    /// The server takes no uploads, or none in the format of this version.
    Disabled,
    /// Every match was settled before.
    Idle,
    /// Every new match is settled now.
    Synced,
    /// The server left at least one match for a later attempt.
    Incomplete,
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
        && manifest.telemetry.boards_version == Some(BOARDS_VERSION)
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
    let doc = tb_grbr::ReplayDocument::parse(&bytes)
        .ok()
        .filter(|doc| !doc.is_generated())?;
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

fn encode_replay(bytes: &[u8], hash: [u8; 32]) -> Option<ContributePayload> {
    let (build, projected) = tb_tmf::upload_replay(bytes, hash).ok()?;
    let build = u32::try_from(build).ok()?;
    let archive = tb_tmf::encode_upload_archive(&projected).ok()?;
    let zstd_payload = zstd::stream::encode_all(archive.as_slice(), ZSTD_LEVEL).ok()?;
    let boards = tb_tmf::MatchBoards::from_replay(bytes)
        .map(|boards| boards.encode())
        .transpose()
        .ok()?;
    Some(ContributePayload {
        game_build: build,
        dedupe_hash: hash,
        zstd_payload,
        boards,
    })
}

fn fits_server_limit(payload: &ContributePayload) -> bool {
    payload.zstd_payload.len() <= MAX_CONTRIBUTE_FIELD_BYTES
        && payload
            .boards
            .as_ref()
            .is_none_or(|boards| boards.len() <= MAX_CONTRIBUTE_FIELD_BYTES)
}

/// Write down what the server confirmed. A match without a clear answer stays open.
/// Returns whether every sent match is settled.
fn record_results(
    ledger: &mut UploadLedger,
    sent: &[ContributePayload],
    response: &ContributeResponse,
) -> bool {
    let mut settled = true;
    for payload in sent {
        let hash = &payload.dedupe_hash;
        let result = response.results.iter().find(|r| r.dedupe_hash == *hash);
        match result.map(|result| result.status) {
            Some(ContributeStatus::Accepted) => ledger.record_stored(hash, true),
            Some(ContributeStatus::Duplicate) => ledger.record_stored(hash, false),
            Some(ContributeStatus::Rejected) => ledger.record_rejected(hash, APP_VERSION),
            Some(ContributeStatus::Retry | ContributeStatus::Unknown) | None => settled = false,
        }
    }
    settled
}

/// Matches waiting for the next request.
#[derive(Default)]
struct Batch {
    payloads: Vec<ContributePayload>,
    json_bytes: usize,
}

impl Batch {
    fn push(&mut self, payload: ContributePayload, json_bytes: usize) {
        self.payloads.push(payload);
        self.json_bytes += json_bytes;
    }

    fn has_room(&self, json_bytes: usize, max_matches: usize) -> bool {
        self.payloads.is_empty()
            || (self.payloads.len() < max_matches
                && self.json_bytes + json_bytes <= MAX_BATCH_JSON_BYTES)
    }
}

/// Everything one sync run needs to send a batch.
struct Uploader<'a> {
    client: &'a Client,
    base_url: &'a str,
    tmf_version: String,
    ledger: UploadLedger,
    ledger_path: PathBuf,
    incomplete: bool,
}

impl Uploader<'_> {
    /// Send a batch and save the answer. Returns `None` when the whole request failed.
    async fn send(&mut self, batch: Batch) -> Option<()> {
        let request = ContributeRequest {
            tmf_version: self.tmf_version.clone(),
            payloads: batch.payloads,
        };
        let response = self
            .client
            .post(format!("{}/v1/contribute", self.base_url))
            .timeout(UPLOAD_TIMEOUT)
            .json(&request)
            .send()
            .await
            .ok()
            .filter(|response| response.status().is_success());
        let Some(response) = response else {
            self.finish("offline");
            return None;
        };
        // An unreadable answer confirms nothing, so it counts like an empty one.
        let answer = response.json().await.unwrap_or_default();
        let settled = record_results(&mut self.ledger, &request.payloads, &answer);
        self.incomplete |= !settled;
        self.finish(if settled { "synced" } else { "incomplete" });
        Some(())
    }

    fn finish(&mut self, status: &str) {
        self.ledger.set_status(status);
        // A lost ledger only costs a second upload, which the server answers as a duplicate.
        let _ = self.ledger.save(&self.ledger_path);
    }
}

/// Upload new, eligible replays while `consent` holds. Nothing is requested without it.
pub(crate) async fn sync(
    client: &Client,
    base_url: &str,
    data_root: &Path,
    scan_root: &Path,
    consent: impl Fn() -> bool,
) -> SyncOutcome {
    if !consent() {
        return SyncOutcome::SkippedOptIn;
    }
    let Some(manifest) = manifest::load_or_fetch(client, base_url, data_root).await else {
        return SyncOutcome::Offline;
    };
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
        _ => return SyncOutcome::Incomplete,
    };

    let min_build = manifest.telemetry.min_build;
    let max_matches = usize::try_from(manifest.telemetry.max_batch_size).unwrap_or(usize::MAX);
    let ledger_path = UploadLedger::path(data_root);
    let mut uploader = Uploader {
        client,
        base_url,
        tmf_version: manifest.telemetry.tmf_version,
        ledger: UploadLedger::load(&ledger_path),
        ledger_path,
        incomplete: false,
    };
    let mut seen_this_run = BTreeSet::new();
    let mut batch = Batch::default();
    let mut sent_any = false;

    for path in replay_paths {
        if !consent() {
            return SyncOutcome::SkippedOptIn;
        }
        let inspected = tauri::async_runtime::spawn_blocking(move || inspect_replay(&path)).await;
        let Ok(Some(candidate)) = inspected else {
            continue;
        };
        let hash = candidate.hash;
        if candidate.build < min_build
            || uploader.ledger.is_uploaded(&hash)
            || uploader.ledger.is_uploaded(&candidate.legacy_hash)
            || uploader.ledger.is_rejected(&hash, APP_VERSION)
            || !seen_this_run.insert(hash)
        {
            continue;
        }
        let encoded = tauri::async_runtime::spawn_blocking(move || {
            let payload = encode_replay(&candidate.bytes, hash)?;
            let json_bytes = serde_json::to_vec(&payload).ok()?.len();
            Some((payload, json_bytes))
        })
        .await;
        let Ok(Some((payload, json_bytes))) = encoded else {
            continue;
        };
        if !fits_server_limit(&payload) {
            uploader.ledger.record_rejected(&hash, APP_VERSION);
            let _ = uploader.ledger.save(&uploader.ledger_path);
            continue;
        }
        if !batch.has_room(json_bytes, max_matches) {
            if !consent() {
                return SyncOutcome::SkippedOptIn;
            }
            if uploader.send(std::mem::take(&mut batch)).await.is_none() {
                return SyncOutcome::Offline;
            }
            sent_any = true;
        }
        batch.push(payload, json_bytes);
    }

    if !batch.payloads.is_empty() {
        if !consent() {
            return SyncOutcome::SkippedOptIn;
        }
        if uploader.send(batch).await.is_none() {
            return SyncOutcome::Offline;
        }
        sent_any = true;
    }
    match (uploader.incomplete, sent_any) {
        (true, _) => SyncOutcome::Incomplete,
        (false, true) => SyncOutcome::Synced,
        (false, false) => SyncOutcome::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::test_support::{
        MockResponse, MockServer, RecordedRequest, zip_names, zstd_decode,
    };
    use std::cell::Cell;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tb_protocol::ContributeResult;

    const RANKED_2379: &str = "ranked-2379.grbr";
    const DRAW_2379: &str = "draw-final-2379.grbr";
    const CLEAN_2409: &str = "2409/match-clean-2409.grbr";

    static RUNTIME_GATE: Mutex<()> = Mutex::new(());

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        let _guard = RUNTIME_GATE.lock().unwrap_or_else(|e| e.into_inner());
        tauri::async_runtime::block_on(future)
    }

    fn manifest_json(min_build: u32, max_batch_size: u32, uploads_enabled: bool) -> String {
        serde_json::json!({
            "manifest_version": MANIFEST_VERSION,
            "telemetry": {
                "uploads_enabled": uploads_enabled,
                "min_build": min_build,
                "tmf_version": TMF_VERSION,
                "max_batch_size": max_batch_size,
                "boards_version": BOARDS_VERSION,
            },
            "builds": {}
        })
        .to_string()
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/replays")
            .join(name)
    }

    fn sent_matches(request: &RecordedRequest) -> ContributeRequest {
        serde_json::from_slice(&request.body).unwrap()
    }

    /// The answer of a server that gives every sent match the same status.
    fn answer(request: &RecordedRequest, status: ContributeStatus) -> MockResponse {
        let results: Vec<ContributeResult> = sent_matches(request)
            .payloads
            .iter()
            .map(|payload| ContributeResult {
                dedupe_hash: payload.dedupe_hash,
                status,
                reason: None,
            })
            .collect();
        let response = ContributeResponse {
            accepted: results.len(),
            results,
            ..ContributeResponse::default()
        };
        MockResponse::json(202, &serde_json::to_string(&response).unwrap())
    }

    /// Serve `manifest` and let `contribute` answer the uploads.
    fn cloud(
        manifest: String,
        contribute: impl Fn(&RecordedRequest) -> MockResponse + Send + Sync + 'static,
    ) -> MockServer {
        MockServer::start(move |request| match request.path.as_str() {
            "/v1/manifest.json" => MockResponse::json(200, &manifest),
            "/v1/contribute" => contribute(request),
            _ => MockResponse::json(404, "{}"),
        })
    }

    struct Desktop {
        data: tempfile::TempDir,
        replays: tempfile::TempDir,
    }

    impl Desktop {
        fn with_replays(fixtures: &[&str]) -> Self {
            let desktop = Self {
                data: tempfile::tempdir().unwrap(),
                replays: tempfile::tempdir().unwrap(),
            };
            for (index, name) in fixtures.iter().enumerate() {
                let target = desktop.replays.path().join(format!("{index}.grbr"));
                fs::copy(fixture(name), target).unwrap();
            }
            desktop
        }

        fn sync_while(&self, base_url: &str, consent: impl Fn() -> bool) -> SyncOutcome {
            block_on(sync(
                &build_client().unwrap(),
                base_url,
                self.data.path(),
                self.replays.path(),
                consent,
            ))
        }

        fn sync(&self, server: &MockServer) -> SyncOutcome {
            self.sync_while(&server.base_url(), || true)
        }

        fn ledger(&self) -> UploadLedger {
            UploadLedger::load(&UploadLedger::path(self.data.path()))
        }
    }

    fn uploads(server: &MockServer) -> Vec<ContributeRequest> {
        server
            .requests()
            .iter()
            .filter(|request| request.method == "POST")
            .map(sent_matches)
            .collect()
    }

    /// A renamed export passes the scan, so the content has to stop it.
    #[test]
    fn a_board_exported_for_the_game_is_never_uploaded() {
        let bytes = include_bytes!("../../../../fixtures/replays/2409/match-clean-2409.grbr");
        let game = tb_grbr::parse_replay(bytes, "", None).unwrap();
        let [blue, red] = game.meta.players.as_slice() else {
            panic!("fixture is not a duel");
        };
        let file = tb_combat::board_replay(&game.rounds[1], &blue.id, &red.id, None).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("match.grbr");
        fs::write(&path, bytes).unwrap();
        assert!(inspect_replay(&path).is_some());
        fs::write(&path, &file).unwrap();
        assert!(inspect_replay(&path).is_none());
        assert!(encode_replay(&file, [0; 32]).is_none());
        assert!(tb_tmf::MatchBoards::from_replay(&file).is_none());
    }

    #[test]
    fn nothing_is_requested_without_consent() {
        let server = cloud(manifest_json(2379, 8, true), |request| {
            answer(request, ContributeStatus::Accepted)
        });
        let desktop = Desktop::with_replays(&[CLEAN_2409]);
        let outcome = desktop.sync_while(&server.base_url(), || false);
        assert_eq!(outcome, SyncOutcome::SkippedOptIn);
        assert!(server.requests().is_empty());
        assert_eq!(desktop.ledger(), UploadLedger::default());
    }

    #[test]
    fn withdrawn_consent_stops_before_the_next_upload() {
        let desktop = Desktop::with_replays(&[RANKED_2379, DRAW_2379]);

        // Withdrawn while the manifest loads.
        let server = cloud(manifest_json(2379, 1, true), |request| {
            answer(request, ContributeStatus::Accepted)
        });
        let checks = Cell::new(0);
        let outcome = desktop.sync_while(&server.base_url(), || {
            checks.set(checks.get() + 1);
            checks.get() == 1
        });
        assert_eq!(outcome, SyncOutcome::SkippedOptIn);
        assert!(uploads(&server).is_empty());

        // Withdrawn while the first of two batches is on its way.
        let sent = std::sync::Arc::new(AtomicUsize::new(0));
        let server_sent = std::sync::Arc::clone(&sent);
        let server = cloud(manifest_json(2379, 1, true), move |request| {
            server_sent.fetch_add(1, Ordering::SeqCst);
            answer(request, ContributeStatus::Accepted)
        });
        let outcome = desktop.sync_while(&server.base_url(), || sent.load(Ordering::SeqCst) == 0);
        assert_eq!(outcome, SyncOutcome::SkippedOptIn);
        assert_eq!(uploads(&server).len(), 1);
        assert_eq!(desktop.ledger().contributed_matches, 1);
    }

    #[test]
    fn canonical_hash_is_perspective_invariant_for_replay_records() {
        let bytes = fs::read(fixture(RANKED_2379)).unwrap();
        let raw = tb_grbr::parse_raw_replay(&bytes, "").unwrap();
        let forward = legacy_hash(&raw).unwrap();
        let mut reversed = raw.clone();
        reversed.players.reverse();
        let reverse = legacy_hash(&reversed).unwrap();
        assert_eq!(forward, reverse);
    }

    #[test]
    fn contribution_ignores_source_extensions_and_player_names() {
        let path = fixture(RANKED_2379);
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
            "/v1/contribute" => answer(request, ContributeStatus::Accepted),
            _ => MockResponse::json(500, "{}"),
        });
        let desktop = Desktop::with_replays(&[RANKED_2379]);
        let cached: Manifest = serde_json::from_str(&manifest_json(2379, 8, true)).unwrap();
        manifest::save_cache(desktop.data.path(), &cached).unwrap();
        assert_eq!(desktop.sync(&server), SyncOutcome::Synced);
        assert_eq!(uploads(&server).len(), 1);
    }

    #[test]
    fn a_confirmed_match_is_sent_once() {
        let server = cloud(manifest_json(2379, 8, true), |request| {
            answer(request, ContributeStatus::Accepted)
        });
        let desktop = Desktop::with_replays(&[RANKED_2379]);
        assert_eq!(desktop.sync(&server), SyncOutcome::Synced);

        let requests = server.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method, "GET");
        assert_eq!(requests[0].path, "/v1/manifest.json");
        assert_eq!(requests[1].method, "POST");
        assert_eq!(requests[1].path, "/v1/contribute");
        let request = sent_matches(&requests[1]);
        assert_eq!(request.tmf_version, "0.4");
        assert_eq!(request.payloads.len(), 1);
        assert_eq!(request.payloads[0].game_build, 2379);
        let archive = zstd_decode(&request.payloads[0].zstd_payload);
        let names = zip_names(&archive);
        assert!(names.contains(&"match_meta.parquet".to_owned()));
        assert!(!names.iter().any(|name| name.contains("raw_extensions")));

        assert_eq!(desktop.ledger().contributed_matches, 1);
        assert!(
            desktop
                .ledger()
                .is_uploaded(&request.payloads[0].dedupe_hash)
        );
        assert!(manifest::load_cached(desktop.data.path()).is_some());

        // A second run fetches the manifest again but never re-uploads the match.
        assert_eq!(desktop.sync(&server), SyncOutcome::Idle);
        assert_eq!(uploads(&server).len(), 1);
        assert_eq!(desktop.ledger().contributed_matches, 1);
    }

    #[test]
    fn a_match_the_server_already_has_is_settled_but_not_counted() {
        let server = cloud(manifest_json(2379, 8, true), |request| {
            answer(request, ContributeStatus::Duplicate)
        });
        let desktop = Desktop::with_replays(&[RANKED_2379]);
        assert_eq!(desktop.sync(&server), SyncOutcome::Synced);
        assert_eq!(desktop.sync(&server), SyncOutcome::Idle);
        assert_eq!(uploads(&server).len(), 1);
        assert_eq!(desktop.ledger().contributed_matches, 0);
    }

    #[test]
    fn a_refused_match_is_not_uploaded_and_not_sent_again() {
        let server = cloud(manifest_json(2379, 8, true), |request| {
            answer(request, ContributeStatus::Rejected)
        });
        let desktop = Desktop::with_replays(&[RANKED_2379]);
        assert_eq!(desktop.sync(&server), SyncOutcome::Synced);
        assert_eq!(desktop.sync(&server), SyncOutcome::Idle);
        assert_eq!(uploads(&server).len(), 1);

        let ledger = desktop.ledger();
        assert!(ledger.uploaded_hashes.is_empty());
        assert_eq!(ledger.rejected_hashes.len(), 1);
        assert_eq!(ledger.contributed_matches, 0);
    }

    #[test]
    fn matches_without_a_clear_answer_stay_open() {
        type Answer = fn(&RecordedRequest) -> MockResponse;
        let unclear: [(&str, Answer); 7] = [
            ("empty body", |_| MockResponse::json(202, "")),
            ("empty object", |_| MockResponse::json(202, "{}")),
            ("unreadable body", |_| {
                MockResponse::json(202, "<html>busy</html>")
            }),
            ("counts of an older server", |_| {
                MockResponse::json(202, r#"{"accepted":1,"duplicates":0}"#)
            }),
            ("another match", |_| {
                let other = ContributeResponse {
                    accepted: 1,
                    results: vec![ContributeResult {
                        dedupe_hash: [0; 32],
                        status: ContributeStatus::Accepted,
                        reason: None,
                    }],
                    ..ContributeResponse::default()
                };
                MockResponse::json(202, &serde_json::to_string(&other).unwrap())
            }),
            ("retry", |request| answer(request, ContributeStatus::Retry)),
            ("newer status", |request| {
                let hash = sent_matches(request).payloads[0].dedupe_hash;
                let body = serde_json::json!({
                    "accepted": 1,
                    "duplicates": 0,
                    "results": [{"dedupe_hash": hash, "status": "quarantined"}],
                });
                MockResponse::json(202, &body.to_string())
            }),
        ];
        for (case, unclear_answer) in unclear {
            let desktop = Desktop::with_replays(&[RANKED_2379]);
            let server = cloud(manifest_json(2379, 8, true), unclear_answer);
            assert_eq!(desktop.sync(&server), SyncOutcome::Incomplete, "{case}");
            let ledger = desktop.ledger();
            assert!(ledger.uploaded_hashes.is_empty(), "{case}");
            assert!(ledger.rejected_hashes.is_empty(), "{case}");
            assert_eq!(ledger.contributed_matches, 0, "{case}");

            let working = cloud(manifest_json(2379, 8, true), |request| {
                answer(request, ContributeStatus::Accepted)
            });
            assert_eq!(desktop.sync(&working), SyncOutcome::Synced, "{case}");
            assert_eq!(desktop.ledger().contributed_matches, 1, "{case}");
        }
    }

    #[test]
    fn a_failed_request_leaves_its_matches_for_the_next_run() {
        let attempts = AtomicUsize::new(0);
        let server = cloud(manifest_json(2379, 8, true), move |request| {
            if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                MockResponse::json(503, r#"{"error":"uploads_disabled"}"#)
            } else {
                answer(request, ContributeStatus::Accepted)
            }
        });
        let desktop = Desktop::with_replays(&[RANKED_2379]);
        assert_eq!(desktop.sync(&server), SyncOutcome::Offline);
        assert_eq!(desktop.ledger().contributed_matches, 0);
        assert!(desktop.ledger().uploaded_hashes.is_empty());
        assert_eq!(desktop.sync(&server), SyncOutcome::Synced);
        assert_eq!(desktop.ledger().contributed_matches, 1);
    }

    #[test]
    fn build_filter_skips_below_min_build_and_accepts_2409() {
        let server = cloud(manifest_json(2409, 8, true), |request| {
            answer(request, ContributeStatus::Accepted)
        });
        let desktop = Desktop::with_replays(&[RANKED_2379, CLEAN_2409]);
        assert_eq!(desktop.sync(&server), SyncOutcome::Synced);
        let uploads = uploads(&server);
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].payloads.len(), 1);
        assert_eq!(uploads[0].payloads[0].game_build, 2409);
    }

    #[test]
    fn a_1v1_match_carries_its_boards_without_player_data() {
        let server = cloud(manifest_json(2409, 8, true), |request| {
            answer(request, ContributeStatus::Accepted)
        });
        let desktop = Desktop::with_replays(&[CLEAN_2409]);
        assert_eq!(desktop.sync(&server), SyncOutcome::Synced);
        let uploads = uploads(&server);
        let boards = uploads[0].payloads[0].boards.as_ref().unwrap();
        let text = String::from_utf8(zstd_decode(boards)).unwrap();
        assert!(text.contains("\"rounds\""));

        let replay = fs::read(fixture(CLEAN_2409)).unwrap();
        let doc = tb_grbr::ReplayDocument::parse(&replay).unwrap();
        for player in doc.players() {
            for field in ["name", "id"] {
                if let Some(value) = player.field(field).filter(|value| value.len() > 3) {
                    assert!(!text.contains(value), "boards contain the player {field}");
                }
            }
        }
    }

    #[test]
    fn batch_size_splits_uploads_into_multiple_requests() {
        let server = cloud(manifest_json(2379, 1, true), |request| {
            answer(request, ContributeStatus::Accepted)
        });
        let desktop = Desktop::with_replays(&[RANKED_2379, DRAW_2379]);
        assert_eq!(desktop.sync(&server), SyncOutcome::Synced);
        let uploads = uploads(&server);
        assert_eq!(uploads.len(), 2);
        assert!(uploads.iter().all(|request| request.payloads.len() == 1));
        assert_eq!(desktop.ledger().contributed_matches, 2);
    }

    #[test]
    fn a_batch_has_no_room_beyond_its_size_or_count() {
        let payload = || ContributePayload {
            game_build: 2409,
            dedupe_hash: [1; 32],
            zstd_payload: Vec::new(),
            boards: None,
        };
        let mut batch = Batch::default();
        assert!(batch.has_room(MAX_BATCH_JSON_BYTES + 1, 8));
        batch.push(payload(), MAX_BATCH_JSON_BYTES - 10);
        assert!(batch.has_room(10, 8));
        assert!(!batch.has_room(11, 8));
        assert!(!batch.has_room(10, 1));
    }

    #[test]
    fn a_match_above_the_server_limit_is_not_sent() {
        let mut payload = ContributePayload {
            game_build: 2409,
            dedupe_hash: [1; 32],
            zstd_payload: vec![0; MAX_CONTRIBUTE_FIELD_BYTES],
            boards: Some(vec![0; MAX_CONTRIBUTE_FIELD_BYTES]),
        };
        assert!(fits_server_limit(&payload));
        payload.boards = Some(vec![0; MAX_CONTRIBUTE_FIELD_BYTES + 1]);
        assert!(!fits_server_limit(&payload));
        payload.boards = None;
        payload.zstd_payload.push(0);
        assert!(!fits_server_limit(&payload));
    }

    #[test]
    fn disabled_manifest_never_posts() {
        let server = cloud(manifest_json(2379, 8, false), |request| {
            answer(request, ContributeStatus::Accepted)
        });
        let desktop = Desktop::with_replays(&[RANKED_2379]);
        assert_eq!(desktop.sync(&server), SyncOutcome::Disabled);
        assert_eq!(server.requests().len(), 1);
    }

    #[test]
    fn a_server_with_another_format_gets_nothing() {
        let incompatible = [
            ("tmf_version", serde_json::json!("9.9")),
            ("max_batch_size", serde_json::json!(0)),
            ("boards_version", serde_json::json!(BOARDS_VERSION + 1)),
            // The manifest of a server that predates the upload of boards.
            ("boards_version", serde_json::Value::Null),
        ];
        for (field, value) in incompatible {
            let mut manifest: serde_json::Value =
                serde_json::from_str(&manifest_json(2379, 8, true)).unwrap();
            manifest["telemetry"][field] = value.clone();
            let server = cloud(manifest.to_string(), |request| {
                answer(request, ContributeStatus::Accepted)
            });
            let desktop = Desktop::with_replays(&[RANKED_2379]);
            assert_eq!(
                desktop.sync(&server),
                SyncOutcome::Disabled,
                "{field}: {value}"
            );
            assert!(uploads(&server).is_empty(), "{field}: {value}");
        }
    }

    /// Runs against a cloud server on this machine, for example
    /// `TB_LOCAL_CLOUD_URL=http://127.0.0.1:8080 cargo test -p tb-desktop -- --ignored local_cloud`.
    #[test]
    #[ignore = "needs a local cloud server"]
    fn local_cloud_stores_a_match_once() {
        let base_url = std::env::var("TB_LOCAL_CLOUD_URL").expect("TB_LOCAL_CLOUD_URL");
        assert!(
            base_url.starts_with("http://127.0.0.1:"),
            "only a server on this machine may receive test uploads"
        );
        let desktop = Desktop::with_replays(&[CLEAN_2409]);
        assert_eq!(desktop.sync_while(&base_url, || true), SyncOutcome::Synced);
        assert_eq!(desktop.ledger().uploaded_hashes.len(), 1);
        assert_eq!(desktop.sync_while(&base_url, || true), SyncOutcome::Idle);

        // A second machine with the same match is told that the server has it.
        let other = Desktop::with_replays(&[CLEAN_2409]);
        assert_eq!(other.sync_while(&base_url, || true), SyncOutcome::Synced);
        assert_eq!(other.ledger().uploaded_hashes.len(), 1);
        assert_eq!(other.ledger().contributed_matches, 0);
    }
}
