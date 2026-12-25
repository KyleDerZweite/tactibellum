# TMF 0.4 corpus and combat research data

The app reads GRBR directly. Only the opt-in upload path sends TMF. Decisions and engine statistics exist only for duels of the simulator's build, currently 2409. For older builds, board rows preserve recorded geometry and equipment and leave engine statistics null. Corpora packed with an earlier pin carry statistics under older rules, so start a new root instead of appending. Private offline archives may include names, commands and the complete original file. Keep those archives local. Use a fresh private directory and run each large command under a memory cap.

The canonical corpus root is `~/.local/share/tactibellum/corpus`. Its layout is:

```
<root>/manifest.json
<root>/splits.parquet
<root>/source=<source>/build=<game_build>/matches/{match_meta,raw_commands,raw_extensions}.parquet
<root>/source=<source>/build=<game_build>/round=<RR>/{round_offers,round_states,board_units,board_effects,board_context,atomic_steps}.parquet
<root>/source=<source>/build=<game_build>/round=<RR>/outcomes/evaluator=<eval>/{round_outcomes,unit_outcomes}.parquet
```

`manifest.json` has `format_version = "0.4"`, the schema hash, catalog hash, table definitions, split counts and nested row counts per source, build and evaluator. `splits.parquet` contains `match_id`, `source`, `game_build`, `split` (`train`/`val`/`test`, 85/7.5/7.5) and `cv_fold` (`0..4`), stratified by `source` and `game_build` and ordered deterministically by match ID hash. All 11 Parquet tables keep their partition columns (`source`, `game_build`, `round`, `evaluator` where applicable) inside the files, so readers use `hive_partitioning=False` with path globs. A table has one file per table and round; files larger than 50,000 rows use `_part_NNNN` suffixes. Writes go through a temporary file and atomic rename; existing outputs refuse overwrite unless `--overwrite` is passed. A `.tmf` single-match ZIP uses the same table schemas, and `tmf pack`/`tmf restore` preserve the original replay envelope byte for byte.

## Shared crates

- `tb-tmf` (`crates/core/tmf`) owns the schema, replay conversion and upload projection. The tools crate enables the separate `offline` feature for corpus management, relabeling and feature extraction. `crates/tools/examples/tmf/main.rs` is only a thin CLI shell over this library.
- `tb-protocol` (`crates/core/protocol`) owns the serializable client/service contracts (`Manifest`, `ContributeRequest`/`ContributeResponse`, `canonical_match_hash`). It has no HTTP or server-runtime dependencies and builds for WASM.
- `tb_tmf::project_upload` produces the only type accepted by the upload encoder. It omits original bytes, extensions, raw command payloads, free-form JSON, identifiers and parent IDs. Numeric gameplay fields and enumerated labels remain. Consumers must accept null payload columns. Unknown command types have no uploaded label.
- Contribution identity v2 hashes the build, length-prefixed battle ID, system seed and sorted player seeds. No player names, account IDs, file paths or serialized parser objects enter this identity. The desktop still consults the old ledger to avoid resending existing contributions. Missing required identity fields prevent upload.
- Desktop opt-in telemetry (`apps/desktop/src/telemetry.rs`) is off by default (`telemetry_opt_in = false`); no cloud request is made without it. When enabled, it fetches and caches `GET /v1/manifest.json` in the app data directory, honors `uploads_enabled`, `min_build`, `tmf_version` and `max_batch_size`, and posts zstd-compressed anonymous TMF archives (no `raw_extensions`) to `POST /v1/contribute`. Uploaded canonical hashes and the contribution counter live in `telemetry-state.json`; failures stay silent and retry on the next start. Configure the base URL with `TACTIBELLUM_CLOUD_BASE_URL` or the `cloud_base_url` app key.

## Contribution reader contract

Each contribution contains one zstd frame wrapping a ZIP of Parquet files. Decode in that order with limits on both expanded sizes. The ZIP uses stored entries and may use ZIP64. Check the expected table names, reject duplicates and refuse private `raw_extensions.parquet`. Read `match_meta.parquet` first and verify format, schema, build and the hexadecimal `match_id` against the request's dedupe hash. The archive contains no JSON array of simulation inputs. Build evaluation inputs from the available typed rows and keep unsupported builds or incomplete layouts separate from failed simulations.

The v2 identity cannot be reconstructed from anonymous rows alone. Do not equate historical keys with new keys without a trusted mapping. Recompute derived features and labels from source when the reconstruction changes, including purchases following Elite Recruitment. A redacted archive may lack the action details required for this repair.

## Match boards

A TMF archive has no techs, officers, walls or spells for older builds, so its fights cannot be simulated again. For a 1v1, `ContributePayload.boards` carries them next to the archive. `tb_tmf::MatchBoards` is the only writer and reader, shared by the desktop client and the server: `from_replay` anonymizes a replay, `encode` writes zstd-compressed JSON, `decode` reads it.

- **Contents:** match seed, map ID and one `RoundSnapshot` per round with a recorded result. Each side holds its squads, officers, tower upgrades, devices, spells, standing constructions and zones, unlocked units, supply figures and reactor HP. The outcome holds result, reactor HP, damage dealt and surviving mechs. The sides are called `blue` and `red`.
- **Left out:** player IDs, names, MMR, match ID, start time, actions, removed units, fight report details and the rest of the checkpoint (loadout, inventory, shop offers). Display names are cleared. A blueprint is named `blueprint:<id>`, because blueprints and tower skills share numeric IDs and the simulator tells them apart by name.
- **IDs:** 1 to 64 ASCII letters, digits or `_ : . -`. Unknown IDs stay as recorded. A replay with other text in an ID yields no boards.
- **Version:** `tb_protocol::BOARDS_VERSION`, stored in the JSON. Raise it when a written field is added, removed, renamed or reordered. `decode` refuses every other version.
- **Limits in `decode`:** one zstd frame, 8 MiB of JSON, 1 to 64 rounds in ascending order, 256 entries per list. The largest army in the local corpus has 51 squads. Anything the anonymizer would not have written, including unknown fields, is refused.

Boards that decode can still be invented. A simulation that reproduces the recorded damage proves that a match is consistent in itself, not that it was played.

## Tables

- `match_meta`: one row per match with `parent_match_id`, `variant_id`, `source_build`, `event`, `format_version`, `schema_hash`, `source`, `game_build`, `catalog_hash`, `match_seed`, `mode`, `total_rounds`, `winner`, MMR, specialist IDs.
- `raw_commands`: recorded per-player commands per round with sequence index, type and JSON payload.
- `raw_extensions`: lossless key/value extensions, including `grbr_original`, deployment blobs, `tournament_round` source rows and the `projected_round` layouts of older local replays.
- `board_units`: pre-combat squad geometry, identity, level, techs, items, officer, special flags and tick-zero effective stats.
- `round_outcomes`: per-round evaluator result with `round`, `evaluator`, `winner`, `hp_delta`, remaining values, tower mask, tick count and result hash.
- `unit_outcomes`: per-squad evaluator labels with `squad_uid`, `survived`, `remaining_hp_ratio`, `damage_dealt` and `kills`.
- `board_effects`: devices, constructions, targets and retained control points; `effect_source` distinguishes Mechcore objects from replay-command effects while `source` names the corpus partition.
- `board_context`: per-side tower upgrades, tower actions and global spells.
- `round_offers`: visible shop, tech and opening offers with chosen flag.
- `round_states`: pre-decision perspective observations, including inventory, loadout, visible enemy formations and self state.
- `atomic_steps`: native decision steps with player coordinates, placement lattice columns, payload and terminal actions.

## Reader and validation commands

Build the sim-profile examples and export into the canonical root:

```sh
CORPUS="$HOME/.local/share/tactibellum/corpus"
cargo build --profile sim -p tb-tools --example tmf --example plan_audit
T=target/sim/examples/tmf
"$T" replays "$CORPUS" < paths
gzip -dc data/corpus/tournaments-2340.jsonl.gz |
  "$T" tournaments "$CORPUS" "$ARCHIVE" > "$D/features.jsonl"
"$T" inspect --root "$CORPUS" --source local --build 2409 --round 5 --limit 1
"$T" inspect --root "$CORPUS" --source tournament --build 2340 --round 1 --json
```

Rust readers (`plan_audit`, TMF audits) scan the canonical `source=*/build=*/round=*` directories.

### Mechcore relabel

Tournament rounds (source `tournament`, build `2340`) carry their layouts in `raw_extensions`. Older 1v1 replays (source `local`, builds before the current one) are projected under current rules when `tmf replays` imports them: their boards get current stats and a `projected_round` layout. Their recorded result stays in `evaluator=grbr_ground_truth`. Relabel simulates each pre-combat board round-isolated with the pinned Mechcore in parallel and writes `outcomes/evaluator=mechcore_2409/{round_outcomes,unit_outcomes}.parquet` without touching `evaluator=tournament_hp`:

```sh
"$T" relabel --root "$CORPUS" --source tournament --build 2340 \
  --evaluator mechcore_2409 --rounds 1..5 --threads 8 --limit 20
"$T" relabel --root "$CORPUS" --source local --build 2386
```

The default evaluator name follows the simulator's build. `--threads` defaults to `num_cpus - 1`. Complete round output folders are skipped on resume unless `--overwrite` is passed. Progress prints boards, boards/s and ETA per round. The relabel writes unit `survived`, `remaining_hp_ratio`, `damage_dealt`, `kills` and round `hp_delta` (`red_core_damage - blue_core_damage`, winner 0 blue, 1 red, -1 draw). A board that Mechcore refuses is skipped with a warning and recorded in `outcomes/evaluator=<eval>/failures.jsonl`; the round still counts as complete on resume once all boards are labeled or failed.

## Python readers and training pipeline

The Python dataset readers, surrogate/encoder-v3 models, policy training, cross-validation, rollout gate, transitions and experiment notebooks moved to the private `tactibellum-cloud` repository (`ml/src/tb_ml/`). Do not duplicate the ML/training pipeline in the public client repo.

- TMF/decision readers: `ml/src/tb_ml/data/{corpus,decisions,packing}.py`
- Surrogate/encoder and policy models: `ml/src/tb_ml/models/{encoder,surrogate,policy,baselines}.py` and `ml/src/tb_ml/training/{surrogate,policy}.py`
- Cross-validation and rollout gate: `ml/src/tb_ml/eval/{cv,rollout_gate}.py`
- Self-play, transitions and experiments: `ml/src/tb_ml/{selfplay/arena,eval/transitions,experiments/*}.py`, notebooks under `ml/notebooks/`

Run those scripts from `tactibellum-cloud` (`python3 -m tb_ml...`). Private datasets, checkpoints and evaluation results stay out of both Git repositories.
