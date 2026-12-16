# TMF 0.1 and the combat pilot

TMF contains private replay data, including names, commands and the complete original file. Keep all outputs local. Use a fresh private directory and run each large command under a memory cap. The examples below use a list of local paths, one per line.

```sh
umask 077
D=$(mktemp -d "$HOME/tmf.XXXXXX")
cargo build --profile sim -p tb-tools --example tmf --example expand_boards
T=target/sim/examples/tmf
systemd-run --user --scope -p MemoryMax=4G "$T" replays "$D/recorded" < paths
"$T" features < paths > "$D/features.jsonl"
systemd-run --user --scope -p MemoryMax=4G target/sim/examples/expand_boards < boards.jsonl > "$D/labels.jsonl"
systemd-run --user --scope -p MemoryMax=4G "$T" pilot "$D/labels.jsonl" "$D/pilot" < boards.jsonl
uv run --with duckdb python -m lab.datasets.tmf "$D/pilot" boards.jsonl
systemd-run --user --scope -p MemoryMax=7G python3 -m lab.training.boards v3 "$D" boards.jsonl
```

Use the [V2 pilot input](../operations/00_development.md#offline-mechcore-surrogate-experiments). The final command requires DuckDB, PyTorch and NumPy. For individual files use `tmf pack INPUT.grbr OUTPUT.tmf` and `tmf restore INPUT.tmf OUTPUT.grbr`.

## Data contract

- Six Zstd Parquet tables share a schema between stored ZIP archives and build partitions. Shards hold up to 1,000 records. The BLAKE3 ID covers the original envelope in `raw_extensions`. Restore verifies those bytes. It does not synthesize replays from edited commands. Sequence numbers are local to each player and round. Unknown timestamps, XP and missing labels remain null.
- Recorded pre-combat squads are projected only for build 2386 duels. The signed target is blue reactor damage dealt minus red damage dealt. Only rounds with both scores contribute. There are no inferred real survival labels.
- Each counterfactual has its own input hash and source match group (`parent_match_id`). Never split variants independently. Use world coordinates, negate both axes for the red local frame. Squad IDs are twice the original index plus side. Technology bits follow sorted catalog tech keys for each unit. Special bits 0–4 mark electromagnetic, acid, ignite, shield and replicate techs.
- HP and movement come from Mechcore at tick zero. Nominal DPS sums enabled skill damage divided by interval across members. It excludes on-hit effects, burst timing and target mitigation. Footprints and supply use the bundled catalog. Remaining value weights supply by surviving model fraction. Tower bits are energy then research for blue, then red.
- The V3 experiment uses all tournament-derived variants for pretraining and excludes local variants to avoid alias leakage. Real train/validation/test splits use seed 42 on whole match IDs. The spatial baseline shares the 91-feature extractor and has a second damage output. Both models select epochs by validation BCE plus half the Huber loss on damage in thousands. Only synthetic squads supervise survival.

## 2026-12-16 gate results

140 of 140 private archives restored byte-for-byte. DuckDB verified 5,572 synthetic boards and 186,295 matching squad outcomes across six shards. All 66 current-build duels yielded projected boards. Three rounds lacked a projection. Of 485 projected boards, 422 across 64 matches had both recorded damage scores. The other modes and builds remain archival.

The CPU run used 5,176 tournament-derived examples and 282/70/70 recorded train/validation/test rounds (44/10/10 matches). Each model received two passes over the tournament examples and ten passes over recorded training rounds. The historical 65.42% measured agreement with Mechcore on a different sample.

| Model | Recorded accuracy | HP MAE | Brier | Log loss | Selected epoch |
|---|---:|---:|---:|---:|---:|
| Spatial MLP | 48/70 (68.57%) | 677.2 | .21759 | .62437 | 1 |
| V3 | 42/70 (60.00%) | 756.2 | .22209 | .62479 | 5 |
| Spatial + V3 residual | 44/70 (62.86%) | 655.6 | .21537 | .61913 | 1 |

Gate 2 remains open. The exploratory hybrid improved error magnitude but lost four classifications relative to the baseline. Its design followed the first test comparison. Keep this split for regression, use match-grouped validation for model development and reserve new independent matches for the next acceptance test. Do not start the placement audit on these results.
