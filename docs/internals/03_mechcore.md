# Detailed combat

Desktop and CLI call the engine pinned in `crates/combat/mechcore/Cargo.toml`. Each fight starts from its own checkpoint and actions. If the last turn is incomplete, retry the complete prefix. For a snapshot fallback, rotate red coordinates by 180 degrees and flag the result as reconstructed.

Build 2386 is the same-build benchmark. Keep 2379 schema conversions and 2340 upgrades separate. Upgrades can change costs, supply and available units. See the [paired report](../../data/corpus/README.md).

## Contributing to [qbisi/mechcore](https://github.com/qbisi/mechcore)

1. Preserve the failing layout, seed and recorded outcome. Compare the first divergent event.
2. Fix projection errors in Tactibellum. For combat rules or performance, contribute a minimal anonymized regression case and fix upstream. Use the [acceptance cases](04_engine_spec.md) to check behavior.
3. Update both pinned dependencies and the reference revision constant together. Rerun the same layouts and compare coverage, winners, damage and latency.

At `35ee93db`, 62 tournament fights fail during terrain event numbering in both outcome and recording modes. Keep these cases in coverage counts. Recheck them when the engine changes.

Build 2409 replay parsing is supported in `tb-grbr`, but build-2409 combat simulation depends on upstream `qbisi/mechcore` updates beyond the current pin (`35ee93db`). Until that pin moves, keep 2409-native simulation and surrogate inference gated off (see `apps/desktop/src/telemetry/models.rs`).
