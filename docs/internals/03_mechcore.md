# Detailed combat

Desktop and CLI call the engine pinned in `crates/combat/mechcore/Cargo.toml`. Each fight starts from its own checkpoint and actions. If the last turn is incomplete, retry the complete prefix. For a snapshot fallback, rotate red coordinates by 180 degrees and flag the result as reconstructed.

Build 2386 is the same-build benchmark. Keep 2379 schema conversions and 2340 upgrades separate. Upgrades can change costs, supply and available units. See the [paired report](../../data/corpus/README.md).

## Following upstream fixes

1. Preserve the failing layout, seed and recorded outcome. Compare the first divergent event.
2. Update both pinned dependencies and the reference revision constant together. Rerun the same layouts and compare coverage, winners, damage and latency.
3. For an independent implementation, describe observable behavior and acceptance tests in the [engine spec](04_engine_spec.md). Give the implementer that spec and local interfaces.

At `35ee93db`, 62 tournament fights fail during terrain event numbering in both outcome and recording modes. Keep these cases in coverage counts. Recheck them when the engine changes.
