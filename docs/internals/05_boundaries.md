# Product boundaries and research plan

## Current release

Desktop owns local discovery, SQLite, live inputs and Mechcore simulation/coaching. The shared Leptos client also runs in a browser with its own local replay library and no fight engine. One selection feeds all replay views. Keep a single interactive client while the two surfaces share the same workflows.

Each Cargo manifest describes its package. Place a rule in the lowest crate that owns its inputs. Keep one implementation for both seats and all callers. Split a crate when it has a distinct contract, dependency boundary or release target. Keep the monorepo while changes need atomic updates. A separately operated service with different access controls or release cadence can move later.

1. Desktop and CLI select an evaluator, shop and cache. Scope caches to one backend, build and configuration.
2. Actions construct legal candidate boards. Inference orders the shortlist. Search compares complete pairs and returns a report. Production search has no normal dependency on Mechcore.
3. Only the native adapter sees engine types. An opaque deployment preserves fields that a board snapshot cannot represent. The fast simulator and surrogate remain legacy CLI/offline tools only, not active in the app.
4. App builds consume checked-in artifacts under `models/`. CI verifies [purchase export](../../lab/coach/README.md#production-export) and removes the offline scripts before building. Corrupt or incompatible purchase weights fall back to counter coverage. Legacy surrogate tooling writes candidates under `target/` by default, and offline MLP training experiments on Mechcore board variations are research-only with no deployment.

## Replay and reference formats

Keep original GRBR files private for reprocessing. Import GRBR and historical tournament YAML into the existing [round archive](../../data/corpus/README.md). Use MatchSnapshot v2 for app state, round archive v1 for independent fights and coach-episode/v1 for paired transitions. Preserve battle-level splits and distinguish observed, inferred and simulated fields.

Generate a bounded reference sample without running the game. Use a fresh output path.

```sh
systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo run --profile sim -p tb-tools -- eval-corpus data/corpus/local.jsonl.gz \
  --references --limit 16 --workers 2 --out target/fights.jsonl
```

Each `fight/v1` line carries the projection method, source build, simulator build, engine revision, round, deployment including any seed, status, reference damage and separate observed labels. Damage is taken in blue/red order. Winner indices are zero-based. Missing deployments, unsupported modes and refusals stay explicit. Compare settled rows with matching builds, seeds and provenance. A projected 2340 fight under 2386 rules is a compatibility check only. Never feed an earlier prediction into the next reference row. Archive order is stable, and the fixture omits battle IDs and runtime measurements.

Use Parquet for repeated offline scans once measurements justify conversion. For playback, test MCFR interoperability against an in-memory timeline. Adopt a binary recording only after measuring seek time, decoding cost and size against compressed JSONL. Require versioned readers, deterministic round trips and an upgrade path. No new match extension is reserved.

## Future work outside the app release

- **Engine.** Keep Mechcore pinned. Compare fixes on the same fixtures before updating. Add batch, recording and stepping capabilities when consumers need them. Benchmark fights per second separately from complete matches per second. Thousands of fights per second is a research target. Require reproducible seeds, agreement on winner, damage, coverage and important unit interactions on held-out boards, plus no regression against recorded game outcomes before switching. Test disagreements in-game when needed. Testing Grounds remains reserved for that automation.
- **Lab.** The offline CLI uses shared Rust rules. A TUI can follow. Keep checkpoints, experiments and training dependencies outside release builds. Use local CPU workers for fight generation. Run resumable training locally or in Colab on explicitly exported anonymous data. Freeze the split, feature schema, game build, seed and commit. Promote only after the [phase 7 and 8 gates](02_coaching.md) pass. Roll back by restoring the previous artifact and manifest together.
- **Public site.** Deploy separately from the interactive web app. A spectator worker can play public self-play matches at human speed. Pin both policies and engine for a whole match, publish a sanitized event stream, and switch to a newly validated policy between matches at most daily. Keep the previous policy if evaluation fails. Share design tokens if useful. Never expose private replay storage, training credentials or worker controls to the site.
