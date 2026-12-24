# Detailed combat

Desktop and CLI call the engine pinned in `crates/combat/mechcore/Cargo.toml`. Each fight starts from its own checkpoint and actions. If the last turn is incomplete, retry the complete prefix. For a snapshot fallback, rotate red coordinates by 180 degrees and flag the result as reconstructed.

The pin `6856f6bd` simulates game build 2409 (`2.2.0.0.2409`). It is the first upstream state that both carries the 2409 rules and reads the build's equipment commands. Desktop simulation and coaching always apply these rules, also to older replays.

There are two ways to a layout:

- **Commands.** `tb_combat::replay` lets the engine replay the recorded commands. It reads only the simulator's own build. Walls and card offers follow from the match seed, and their pools change between builds, so relabelling an older recording fails.
- **Board.** `tb_combat::from_snapshot` converts the board that `tb-grbr` reconstructs. Older builds, Replay Coach and Live use it. The round's checkpoint supplies what earlier rounds left behind: walls, tower levels, standing Shield Airdrops and standing Sticky Oil. Officers taken this round, unit-specific elite levels and specialist squads come from the reducer.

[`projection.rs`](../../crates/combat/mechcore/tests/projection.rs) settles every 2409 fixture round with recorded damage through both ways and requires the exact value. The [paired report](../../data/corpus/README.md#build-2409) has the measurements.

Three gaps remain in the board projection. A squad moved from one flank to the other carries no travelling state. A squad the player never placed has no position in the last round, and its layout is refused. A random item from Basic Equipment Specialist stays [unresolved](06_grbr.md#equipment-indices) in the last round.

## Contributing to [qbisi/mechcore](https://github.com/qbisi/mechcore)

1. Preserve the failing layout, seed and recorded outcome. Compare the first divergent event.
2. Fix projection errors in Tactibellum. For combat rules or performance, contribute a minimal anonymized regression case and fix upstream. Use the [acceptance cases](04_engine_spec.md) to check behavior.
3. Update both pinned dependencies and the reference revision constant together. Rerun the same layouts and compare coverage, winners, damage and latency.

At the previous pin `35ee93db`, 62 tournament fights failed during terrain event numbering. At `6856f6bd`, 40 of those layouts settle and 22 are still refused. Keep refusals in coverage counts and recheck them when the engine changes.

Surrogate inference stays off for build 2409. Its models are trained per build and the manifest lists none for 2409 (see `apps/desktop/src/telemetry/models.rs`). The purchase model is likewise a 2386 model. Simulation has no such gate.

The [bundled catalog](../../data/patches/latest.json) describes the same build. Move both together, because a price shown from another build can differ from the one the engine charges.
