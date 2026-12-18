# TMF 0.4 corpus and combat research data

TMF contains private replay data, including names, commands and the complete original file. Keep all outputs local. Use a fresh private directory and run each large command under a memory cap.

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

- `tb-tmf` (`crates/core/tmf`) owns the table schema, atomic corpus reader/writer, replay conversion, relabeling, feature extraction and upload projection. `crates/tools/examples/tmf/main.rs` is only a thin CLI shell over this library.
- `tb-protocol` (`crates/core/protocol`) owns the serializable client/service contracts (`Manifest`, `ContributeRequest`/`ContributeResponse`, `canonical_match_hash`). It has no HTTP or server-runtime dependencies and builds for WASM.
- `tb_tmf::project_upload(&tables, dedupe_hash)` builds the opt-in telemetry projection. It empties `raw_extensions` (listed in `UPLOAD_OMITTED_TABLES`), replaces `match_id`/`parent_match_id` with the canonical dedupe hash and removes known player, battle, account and local-file identifier fields from nested JSON payloads. No upload writer may emit `raw_extensions`.

## Tables

- `match_meta`: one row per match with `parent_match_id`, `variant_id`, `source_build`, `event`, `format_version`, `schema_hash`, `source`, `game_build`, `catalog_hash`, `match_seed`, `mode`, `total_rounds`, `winner`, MMR, specialist IDs.
- `raw_commands`: recorded per-player commands per round with sequence index, type and JSON payload.
- `raw_extensions`: lossless key/value extensions, including `grbr_original`, deployment blobs and `tournament_round` source rows.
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
cargo build --profile sim -p tb-tools --example tmf --example expand_boards --example plan_audit
T=target/sim/examples/tmf
"$T" replays "$CORPUS" < paths
gzip -dc data/corpus/tournaments-2340.jsonl.gz |
  "$T" tournaments "$CORPUS" "$ARCHIVE" > "$D/features.jsonl"
"$T" inspect --root "$CORPUS" --source local --build 2386 --round 5 --limit 1
"$T" inspect --root "$CORPUS" --source tournament --build 2340 --round 1 --json
```

Python readers use the single loader in `lab/datasets/tmf.py`:

```python
from lab.datasets import tmf
tmf.register(db, corpus, "round_states", source="tournament", build="2340", split="train")
```

`register` and `paths` support optional `source`, `build`, `rounds`, `evaluator` and `split` filters; `split` joins `splits.parquet`. `lab.datasets.decisions`, `lab.training.v3` and `lab.training.cv` use this loader. Rust readers (`plan_audit`, TMF audits) scan the canonical `source=*/build=*/round=*` directories.

### Mechcore 2386 tournament relabel

Tournament rounds (source `tournament`, build `2340`) carry their layouts in `raw_extensions`. Relabel simulates each pre-combat board round-isolated with Mechcore 2386 in parallel and writes `outcomes/evaluator=mechcore_2386/{round_outcomes,unit_outcomes}.parquet` without touching `evaluator=tournament_hp`:

```sh
"$T" relabel --root "$CORPUS" --source tournament --build 2340 \
  --evaluator mechcore_2386 --rounds 1..5 --threads 8 --limit 20
```

`--threads` defaults to `num_cpus - 1`. Complete round output folders are skipped on resume unless `--overwrite` is passed. Progress prints boards, boards/s and ETA per round. The relabel writes unit `survived`, `remaining_hp_ratio`, `damage_dealt`, `kills` and round `hp_delta` (`red_core_damage - blue_core_damage`, winner 0 blue, 1 red, -1 draw). A board that Mechcore refuses is skipped with a warning and recorded in `outcomes/evaluator=<eval>/failures.jsonl`; the round still counts as complete on resume once all boards are labeled or failed.

## 2026-12-16 gate results

140 of 140 private archives restored byte-for-byte. DuckDB verified 5,572 synthetic boards and 186,295 matching squad outcomes across six shards. All 66 current-build duels yielded projected boards. Three rounds lacked a projection. Of 485 projected boards, 422 across 64 matches had both recorded damage scores. The other modes and builds remain archival.

The CPU run used 5,176 tournament-derived examples and 282/70/70 recorded train/validation/test rounds (44/10/10 matches). Each model received two passes over the tournament examples and ten passes over recorded training rounds. The historical 65.42% measured agreement with Mechcore on a different sample.

| Model | Recorded accuracy | HP MAE | Brier | Log loss | Selected epoch |
|---|---:|---:|---:|---:|---:|
| Spatial MLP | 48/70 (68.57%) | 677.2 | .21759 | .62437 | 1 |
| V3 | 42/70 (60.00%) | 756.2 | .22209 | .62479 | 5 |
| Spatial + V3 residual | 44/70 (62.86%) | 655.6 | .21537 | .61913 | 1 |

Gate 2 remains open. The exploratory hybrid improved error magnitude but lost four classifications relative to the baseline. Its design followed the first test comparison. Keep this split for regression, use match-grouped validation for model development and reserve new independent matches for the next acceptance test. Do not start the placement audit on these results.

## Five-fold acceptance run

This run supersedes the single split above. The earlier evaluation used a fused PyTorch encoder path that changed predictions for continuous attention biases. The regression test now checks inference against gradient-enabled evaluation.

Use the same private directory, V2 pilot, and paths as above. Install scikit-learn alongside the training dependencies. Run each command under a memory limit.

```sh
mkdir -p "$D/cv"
CORPUS="$HOME/.local/share/tactibellum/corpus"
"$T" replays "$CORPUS" < paths
gzip -dc data/corpus/tournaments-2340.jsonl.gz | "$T" tournaments "$CORPUS" "$ARCHIVE" > "$D/cv/history.jsonl"
"$T" features < paths > "$D/cv/features.jsonl"
"$T" fidelity < paths > "$D/cv/all.fights"
python3 -m lab.training.cv "$CORPUS" boards.jsonl "$D/cv/results.json" --work "$D"
```

All 140 archives round-tripped. Six were outside 1v1. Two 2379 duels lacked projections. Compatible 2379 projections added 459 scored rounds to 422 current rounds. Mechcore reproduced the recorded damage sign in all 881 cases, with HP MAE 0.187 on 2379 and zero on 2386. This is seeded replay fidelity. The separate historical TMF import holds 20,275 tournament rounds, 20,274 layouts and 20,142 one-sided HP observations. Historical outcomes use 2340 rules and stay outside the native replay benchmark.

GroupKFold held out 26 of 130 matches per fold. All 57 local synthetic parent groups mapped uniquely by seed. Excluding variants of held-out parents left 5,486–5,506 simulator examples per fold. Each model trained for three simulator epochs then five recorded epochs at fixed learning rates 0.001 and 0.00015 with AdamW decay 0.05 and 0.1. The two-layer 64-wide encoder used dropout 0.25 and four symmetries. All results below are out of fold. Accuracy excludes one draw.

| Model | Accuracy | Brier | HP MAE | Joint fold wins vs spatial |
|---|---:|---:|---:|---:|
| Spatial | 61.02% | .23431 | 720.1 | — |
| V3 | 57.95% | .24090 | 729.8 | 0/5 |
| Hybrid | 59.89% | .23271 | 705.8 | 2/5 |

The gate requires consistent improvement in all three metrics, with at least four joint wins out of five and a target above 70% as the corpus grows. Hybrid won folds 3 and 4. On 2386 alone it reached 60.10%, .22783 and 689.0 versus 59.38%, .23222 and 711.6. Gate 2 remains open.

## Iterative acquisition pilot

Build the sim profile examples `generate_boards` and `label_proposals`. Run `python3 -m lab.experiments.active "$D/active"` with a fresh output directory. The 91-feature MLP starts from 203,322 synthetic rows and holds out 393 matches (48,992 rows). Each generation ranks fresh paired deployments by uncertainty, labels 64 using Mechcore and updates its weights with those rows and 2,048 replayed examples. A random control gets the same budget. Each generation saves the model and separate V2 boards and expanded labels for TMF. Models select examples. Only the simulator supplies targets.

Two generations produced 256 distinct boards. Four failed random proposals were replaced. Accuracy moved from 63.981% to 63.944% for active selection and 63.940% for random selection. Brier moved from .24229 to .24291 and .24273 respectively. No improvement was established. This experiment measures simulator prediction, not agent playing strength.

Stop the iterative acquisition pilot for now. Two generations of 256 boards are too small to separate selection from noise, and the bottleneck is state completeness on recorded duels rather than ranking more simulator boards.

## Priority-2 diagnostics

### A. Mechcore upper bound on the 881 recorded rounds

`cv.py`'s fidelity check uses exactly the 881 projected scored rounds from 130 recorded 1v1 matches (422 from build 2386 and 459 from build 2379). Mechcore reproduces the recorded damage sign in 881 of 881 rounds (880 of 880 decisive rounds plus one draw). HP MAE is 0.000 HP on build 2386 and 0.187 HP on build 2379, or 0.098 HP over all 881 rounds. This is the deterministic ceiling for a model whose targets come from the simulator for this sample.

### B. Pure-Mechcore pilot holdout (5,572 boards, match split)

Run the same trainer without recorded-round fine-tuning and with five `GroupKFold` folds on pilot `parent_match_id`. Every one of the 5,572 boards is scored out of fold, and every board in a fold's test set has a parent match absent from training. The staged schedule matches acceptance (three passes at learning rate 0.001 and weight decay 0.05, then five passes at 0.00015 and 0.1), here both on the training fold's Mechcore labels. Five draws are excluded from accuracy.

```sh
python3 -m lab.training.cv "$CORPUS" "$BOARDS" "$D/cv/pure.json" --pure
```

| Model | Accuracy | Brier | HP MAE | Joint fold wins vs spatial |
|---|---:|---:|---:|---:|
| Spatial | 62.89% | .22740 | 830.1 | — |
| V3 | 62.92% | .23179 | 828.2 | 1/5 |
| Hybrid | 65.85% | .21789 | 779.0 | 5/5 |

V3 matches spatial accuracy and HP MAE on pure simulator labels, with a slightly worse Brier score and only one joint fold win. Its architecture is not clearly inferior on clean Mechcore boards; the hybrid wins all three metrics in all five folds. No `v3.py` bug fix was triggered. The recorded-round gap is consistent with missing state and simulation-to-reality transfer rather than encoder quality. Gate 2 remains open.

### C. State completeness audit on the 881 rounds

`tmf audit < paths > "$D/cv/audit.jsonl"` reports per-round effect counts from the reconstructed replay snapshot; joining its match IDs and rounds to the 881 projected scored rounds gives:

- `phase`: all 26,736 `board_units` rows across 881 of 881 rounds are `pre_combat`.
- `position_known`: `board_units` has 0 of 26,736 rows with `position_known == false` (0 of 881 rounds). The raw reconstructed snapshot still leaves 18 squads in 18 of 881 rounds (2.04%) without placement evidence; projection fills them before export.
- Non-encoded effects by round:

| Effect or state | Rounds | Share |
|---|---:|---:|
| Active spells | 401 | 45.5% |
| Devices | 335 | 38.0% |
| Non-empty `tower_upgrades` (incl. 25 rounds with tower strengthen) | 674 | 76.5% |
| Shields, any (58 unit shield techs, 48 shield spells, 158 shield devices; categories overlap) | 226 | 25.7% |
| Debuff techs (electromagnetic, acid or ignite) | 67 | 7.6% |
| Regular unit techs | 633 | 71.8% |
| Unit items | 263 | 29.9% |
| Any of spells, devices, shields, tower upgrades or debuffs | 757 | 85.9% |
| Any state absent from V3 input (incl. regular techs and items) | 802 | 91.0% |

V3 sees only squad stats, positions, level and the five-bit `special_flag_mask` (electromagnetic, acid, ignite, shield, replicate); 134 of 881 rounds (15.2%) have a non-zero mask. Active spells, devices, tower upgrades, regular unit techs and items are absent from V3 input, and shields from spells or devices are not in the mask. The 91-feature spatial path adds aggregate counts for spells, devices and tower upgrades, but no positions or identities.

## TMF 0.2 deployment state

Re-export both datasets into fresh directories. The replay envelope still defines identity. The two new tables use pre-combat world coordinates and share the match and round keys.

- `board_units` stores ordered `item_ids` and nullable `sell_supply` from matching replay instances. The original simulation layouts already carry fitted equipment. The exporter recomputes tick-zero stats from these layouts.
- `board_effects` stores one row per device, construction, target or retained control point. The payload retains multi-point geometry and surviving oil grids. Unknown radii, HP and energy stay null. The source distinguishes Mechcore objects from additional replay commands such as Intensive Training.
- `board_context` stores projected tower state, recorded tower actions and untargeted spells per side. The replay checkpoint separately preserves starting inventory, loadout, construction durability, standing zones, supply parameters and offers. It must not be used wholesale as a policy input.

```sh
"$T" audit < paths > "$D/audit.jsonl"
python3 -m lab.datasets.tmf "$HOME/.local/share/tactibellum/corpus" "$D/audit.jsonl" --recorded
python3 -m lab.datasets.tmf "$D/pilot" "$BOARDS"
```

All 140 archives restored byte-for-byte. The audit found zero category gaps on 881 scored rounds. It compares device, spell point and tower counts and checks for shield and debuff flags. It cannot verify every individual effect or its magnitude. The 4,170 spatial rows include 2,723 constructions, 665 devices, 40 retained points and 742 spell targets. Of those targets, 305 appear only in replay commands. No untargeted spells were observed. The 26,736 squad rows contain 1,349 fitted items and 22,112 known sell values.

## Frozen Hybrid V3 baseline (TMF 0.2)

One repeat of each five-fold run above, with the same parent exclusions, seeds and optimizer schedule. The encoder now uses effect tokens, directed radius membership and per-side global context. Effects have no survival supervision and do not enter the spatial baseline. Accuracy excludes draws.

| Evaluation | Model | Accuracy | Brier | HP MAE | Joint wins |
|---|---|---:|---:|---:|---:|
| Recorded (881) | Spatial | 61.02% | .23431 | 720.1 | — |
| Recorded | V3 | 61.25% | .22905 | 677.7 | 3/5 |
| Recorded | Hybrid | 63.75% | .22298 | 669.4 | 4/5 |
| Pilot (5,572) | Spatial | 62.89% | .22740 | 830.1 | — |
| Pilot | V3 | 64.52% | .22482 | 786.5 | 2/5 |
| Pilot | Hybrid | 67.22% | .21826 | 759.9 | 4/5 |

Phase 2 is complete. Hybrid V3 is the offline baseline. The last recorded fold's Brier margin was only .000034. The pure pilot Brier score increased slightly from .21789 while accuracy and HP error improved. These comparisons do not isolate individual effects or establish live coaching quality. Defer tuning until the tournament decision dataset is available.

## Tournament placement audit

Use the build 2340 archive and its aligned 2386 `eval-corpus` predictions. Keep the seed and original layout, remove one joined squad at a time in layout order, then place it against both armies and all solid obstacles. Repeat for both sides. A switch into a flank sets the travelling flag. Existing squads remain fixed. Reuse the original result only when the layout is unchanged. Measure absolute change in signed reactor damage, and count sign changes including draws.

```sh
cargo build --profile sim -p tb-tools --example snap
for mode in legacy grid; do
  paste <(gzip -dc data/corpus/tournaments-2340.jsonl.gz) "$SCORES" |
    target/sim/examples/snap "$mode" > "$D/$mode.jsonl"
done
python3 -m lab.experiments.snap "$D/legacy.jsonl" "$D/grid.jsonl"
```

Legacy uses the first fitting candidate per row without rotation. Both variants check wall, turret and interceptor footprints. The expanded representation factors placement into a 10 m grid aligned to footprint edges and a rotation bit. It includes the front edge and cells directly behind towers. A stable ID packs the world center in 5 m increments and the rotation. Exact reconstruction measures representational coverage. A policy still has to select a good cell.

Across 20,275 rounds (one without a layout), the 135,761 joined squads had 628 exact centers and 3,157 within 10 m under legacy anchors. Mean displacement was 128.32 m, p95 266.83 m, with 33,790 rotation changes. The grid reproduced all centers and rotations exactly. Of 20,212 settled references, Mechcore refused 25 legacy variants with a terrain numbering error. Among the 20,187 paired rounds the legacy anchors changed 4,747 results (23.52%) and shifted signed damage by 537.07 HP on average. Grid displacement and outcome changes were zero by identity.

## TMF 0.3 decision export

Use the canonical corpus root. The original tournament tarball supplies the opening packs, loadouts and native commands. The exporter checks each decoded round against the published corpus. Omitting the tarball only exports historical combat data.

```sh
cargo build --profile sim -p tb-tools --example tmf
CORPUS="$HOME/.local/share/tactibellum/corpus"
target/sim/examples/tmf replays "$CORPUS" < "$PATHS"
gzip -dc data/corpus/tournaments-2340.jsonl.gz |
  target/sim/examples/tmf tournaments "$CORPUS" "$ARCHIVE" > "$D/features.jsonl"
python3 -m lab.datasets.decisions "$CORPUS"
python3 -m lab.datasets.decisions "$CORPUS" --tournaments
```

- Split by match before expanding perspectives. Keep build 2340 separate. Use only `round_states` and visible offer columns as initial observations. Reserve `chosen`, future steps, combat tables and raw extensions for supervision or reconstruction. Round zero records the opening selection separately.
- Each perspective sees its own inventory, supply, tech loadout and formations. Enemy formations expose only carried units with identity, level, geometry and equipment. Supply estimates stay null. Historical supply comes from the source before Mechcore compatibility adjustments. Use the full unlocked list when IDs exceed the mask.
- `atomic_steps` preserves native payloads in player coordinates. Placement columns use world coordinates. Decode rotation from the low bit of `anchor_id`, then unpack the center on a 145-column lattice starting at (−360, −310) in 5 m increments. A separate `unlock_unit` handles research before purchase.
- The exporter checks each sequence against Mechcore’s full deployment. It folds moves into purchases only when the final state matches exactly. A terminal step carries concession status. The audit checks keyed picks, grid positions, public enemy fields, sequence continuity and tournament perspective coverage.

The full build 2340 audit passed for 2,562 matches in 13 shards. All 20,275 rounds have both perspectives, including the concession without a combat layout. There are 40,550 states, 197,626 offers, 40,549 chosen offers and 472,071 steps including opening and terminal actions.

The private archive round-tripped 142/142 files byte for byte. The decision export covers 1,024 rounds from 134 duels (2,048 states, 9,980 offers, 2,046 choices and 21,689 steps). Two Training Ground snapshots, three 2v2 matches and three FFA matches remain archive-only for policy training. Only completed turns of a truncated duel are included. These counts postdate the frozen benchmark.
