# Product boundaries and research plan

## Current release

This public repository (`tactibellum`) owns the desktop app (`apps/desktop`), the public WASM web client (`apps/web`), framework-free core/combat/coach crates (`crates/`), and checked-in runtime `models/`. The private `tactibellum-cloud` repository owns the backend API/telemetry service, ML training and experiments (`ml/`), and the separate website/public site.

Desktop owns local discovery, SQLite, live inputs and Mechcore simulation/coaching. The shared Leptos client also runs in `apps/web` as a browser client with its own local replay library and no fight engine. The static [tech guide](01_architecture.md#tech-guide) is generated here and served next to that client. It contains catalog data and project notes, never replay data. One selection feeds all replay views. Keep a single interactive client while the two surfaces share the same workflows.

Each Cargo manifest describes its package. Place a rule in the lowest crate that owns its inputs. Keep one implementation for both seats and all callers. Split a crate when it has a distinct contract, dependency boundary or release target. Keep the monorepo while changes need atomic updates. A separately operated service with different access controls or release cadence can move later.

1. Desktop and CLI select an evaluator, shop and cache. Scope caches to one backend, build and configuration.
2. Actions construct legal candidate boards. Inference orders the shortlist. Search compares complete pairs and returns a report. Production search has no normal dependency on Mechcore.
3. Only the native adapter sees engine types. An opaque deployment preserves fields that a board snapshot cannot represent. Live offers contextual counters and projected duels. Replay owns play search.
4. App builds consume checked-in artifacts under `models/`. Corrupt or incompatible purchase weights fall back to counter coverage. Offline ML training, surrogate/policy experiments and evaluation pipelines live in `tactibellum-cloud` (`ml/`); the client runs only approved ONNX models locally via `tb-surrogate`.

## Replay and reference formats

Use [GRBR](06_grbr.md) directly for all local replay analysis. Keep original files private for reprocessing. Import GRBR and historical tournament YAML into the existing [round archive](../../data/corpus/README.md). Use MatchSnapshot v2 for app state, round archive v1 for independent fights and coach-episode/v1 for paired transitions. Preserve battle-level splits and distinguish observed, inferred and simulated fields.

Generate a bounded reference sample without running the game. Use a fresh output path. The published archive needs the [2386 engine revision](../operations/00_development.md#score-the-published-round-archives).

```sh
systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo run --profile sim -p tb-tools -- eval-corpus data/corpus/local.jsonl.gz \
  --references --limit 16 --workers 2 --out target/fights.jsonl
```

Each `fight/v1` line carries the projection method, source build, simulator build, engine revision, round, deployment including any seed, status, reference damage and separate observed labels. Damage is taken in blue/red order. Winner indices are zero-based. Missing deployments, unsupported modes and refusals stay explicit. Compare settled rows with matching builds, seeds and provenance. A projected 2340 fight under 2386 rules is a compatibility check only. Never feed an earlier prediction into the next reference row. Archive order is stable, and the fixture omits battle IDs and runtime measurements.

Use Parquet for repeated offline scans once measurements justify conversion. For playback, test MCFR interoperability against an in-memory timeline. Adopt a binary recording only after measuring seek time, decoding cost and size against compressed JSONL. Require versioned readers, deterministic round trips and an upgrade path. No new match extension is reserved.

## Future work outside the app release

- **Engine.** Contribute simulation fixes and throughput improvements [upstream](03_mechcore.md). Benchmark fights and full matches separately. Compare coverage, winner, damage and latency on the same fixtures before updating the pin. Reserve Testing Grounds for in-game checks.
- **Offline experiments.** Private ML training, offline experiments, checkpoints and training dependencies live in `tactibellum-cloud` and stay outside release builds. Use local CPU workers for fight generation and run resumable training locally or in Colab on explicitly exported anonymous data. Freeze the split, feature schema, game build, seed and commit. Promote only after the [phase 7 and 8 gates](02_coaching.md) pass. Roll back by restoring the previous artifact and manifest together.
- **Public website.** Lives in `tactibellum-cloud`, separate from the public `apps/web` WASM client. A spectator worker can play public self-play matches at human speed. Pin both policies and engine for a whole match, publish a sanitized event stream, and switch to a newly validated policy between matches at most daily. Keep the previous policy if evaluation fails. Share design tokens if useful. Never expose private replay storage, training credentials or worker controls to the site.
