# Detailed combat

Desktop and CLI call the engine pinned in `crates/combat/mechcore/Cargo.toml`. Each fight starts from its own checkpoint and actions. If the last turn is incomplete, retry the complete prefix. For a snapshot fallback, rotate red coordinates by 180 degrees and flag the result as reconstructed.

Mechcore simulates one balance build at a time. The current pin runs build 2409. `tb_combat::replay` reads native actions only from recordings of that build. Every older build goes through the board projection and fights under 2409 rules, so its result is a compatibility check, not a reproduction.

## Board projection

`tb_combat::from_snapshot` builds a fight from a recorded checkpoint. Besides squads it has to carry over everything that already stands on the field or changes a squad's level:

- constructions from the checkpoint, such as walls
- tower strengthen levels
- shields and burning oil left by earlier rounds ([standing.rs](../../crates/combat/mechcore/src/standing.rs))
- officers taken in the same round
- the recruit level each elite officer grants

A missing entry does not fail. It silently changes the winner, which is what [#87](https://github.com/KyleDerZweite/tactibellum/issues/87) reported. [projection.rs](../../crates/combat/mechcore/tests/projection.rs) checks every round of the 2409 fixtures against the recorded result, through both the native and the projected path.

## Fidelity at the current pin

Measured on the replay fixtures in this repository. "Exact" means both reactor damage values match the recording.

| Fixture build | Winners before | Winners now | Exact before | Exact now |
| --- | ---: | ---: | ---: | ---: |
| 2409 | 24 / 27 | 27 / 27 | 4 / 25 | 25 / 25 |
| 2386 | 8 / 8 | 8 / 8 | 8 / 8 | 6 / 8 |
| 2379 | 16 / 16 | 16 / 16 | 15 / 15 | 12 / 15 |
| 2367 | 10 / 12 | 12 / 12 | 2 / 11 | 11 / 11 |
| 2340 | 8 / 8 | 8 / 8 | 2 / 7 | 7 / 7 |

"Before" is `35ee93db` with 2386 rules. Builds 2379 and 2386 lose exact rounds because 2409 changed their balance. The sample is small. The larger [paired report](../../data/corpus/README.md) was measured at the old pin and has not been repeated.

## Contributing to [qbisi/mechcore](https://github.com/qbisi/mechcore)

1. Preserve the failing layout, seed and recorded outcome. Compare the first divergent event.
2. Fix projection errors in Tactibellum. For combat rules or performance, contribute a minimal anonymized regression case and fix upstream. Use the [acceptance cases](04_engine_spec.md) to check behavior.
3. Update both pinned dependencies and the reference revision constant together. Rerun the same layouts and compare coverage, winners, damage and latency.

At the old pin `35ee93db`, 62 tournament fights failed during terrain event numbering in both outcome and recording modes. They have not been rechecked at the current pin. Keep these cases in coverage counts.

The simulator pin and model support are separate. Surrogate inference stays off for 2409 until the model manifest lists that build (see `apps/desktop/src/telemetry/models.rs`).
