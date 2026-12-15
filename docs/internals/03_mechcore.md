# Using mechcore as a simulator reference

Use [qbisi/mechcore](https://github.com/qbisi/mechcore/tree/master) as a second implementation for 1v1 combat. Reimplement useful behavior in Tactibellum's Rust core. Compare both engines with recorded game evidence. A disagreement identifies a case worth investigating. The game decides which result is correct.

This is the comparison design for [coaching milestones 1 and 3](02_coaching.md#implementation-order). The current `eval-sim` runs Tactibellum alone. No external checkout, game decompilation or network access should be needed to run the app or its regression tests.

## Starting reference

The inspected [revision 35ee93db](https://github.com/qbisi/mechcore/tree/35ee93db11d068c7c55a787aa31d1f759fb8de80) declares [game build 2.1.0.3.2386](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/GAME_VERSION). Tactibellum reads 2386 with a 2379 catalog. Shared replay IDs establish parsing compatibility. Combat constants, effects and maps still need checking. Start with real 2386 fights and record catalog differences. Keep 2367 and 2379 results separate. Relabeling an older replay as 2386 would invalidate the comparison.

The [workspace manifest](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/Cargo.toml) declares `MIT OR Apache-2.0`, inherited by [mechcore-engine](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/crates/engine/Cargo.toml). The author has also given the maintainer permission to reuse code. Prefer independent implementations with links to the source rule and revision. For adapted source, record its origin and preserve applicable notices. Keep game data and artwork separate from the Rust code license.

## Where to look

| Upstream source at the inspected revision | Question for Tactibellum |
| --- | --- |
| [Engine facade](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/crates/engine/README.md) and [simulation API](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/crates/engine/src/simulate.rs) | Can the two engines reproduce the same starting positions, member attributes and initial targets before advancing time? |
| [Combat rules](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/docs/rules/combat.md) and [fight modules](https://github.com/qbisi/mechcore/tree/35ee93db11d068c7c55a787aa31d1f759fb8de80/crates/simulation/src/fight) | Which differences arise from member attack timing, target selection, collision avoidance, pathfinding or projectile resolution? |
| [Deployment rules](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/docs/rules/action_legality.md) and [state transitions](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/crates/engine/src/state.rs) | Do both engines accept the same purchase sequence, charge the same supply and produce the same deployment? |
| [Reactor damage](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/docs/rules/reactor_damage.md) and [outcome extraction](https://github.com/qbisi/mechcore/blob/35ee93db11d068c7c55a787aa31d1f759fb8de80/crates/engine/src/outcome.rs) | Do the survivors explain the recorded reactor loss? Which effects remain unresolved? |

## Proposed offline comparison

1. Build the adapter in `tb-tools`. Accept versioned local reference outputs from a pinned engine run. Keep upstream types out of the core and UI. Store the upstream SHA, game build, catalog fingerprints, configuration, local SHA and input digest with each run. Keep raw replays private.
2. Start both simulations from the same pre-fight deployment. Map sides, coordinates, facing, member order, squad IDs, levels, techs, equipment, towers, devices, spells and activation times explicitly. Compare the deployment preview before comparing fights. Reject lossy conversions from the matched sample and count them by reason.
3. Compare winner, draw, timeout, unresolved status and reactor damage separately. For disputed rounds collect limited traces of first target, first impact, casualty order and tower loss. Compare times in common units. Mark observations unavailable when a replay only records the final result.
4. Save a compact report with four counts on the same decided rounds. Both correct, only Tactibellum correct, only mechcore correct, both wrong. Report excluded cases and coverage for each engine. Measure reactor damage error only where the game and both implementations expose comparable damage. Time both on the same machine with equivalent trace collection.
5. Turn the earliest meaningful divergence into a minimal scenario. Preserve the observed game result separately from each simulator prediction. Use pseudonymous fixtures, document the build and keep unresolved hypotheses out of expected game labels.

**Success criterion.** On an untouched set of matches, Tactibellum should win more disagreements than it loses, with uncertainty estimated by resampling matches. Check coverage, damage error, important matchup slices and the live decision budget before claiming an improvement. Agreement with mechcore alone cannot demonstrate progress. Test the final coaching policy separately on legal alternatives.

## Following upstream fixes

At each simulator milestone and game patch, compare the last evaluated SHA with a specific new SHA using [upstream history](https://github.com/qbisi/mechcore/commits/master/). Inspect changes to simulation, engine, catalog, rule documentation and tests. Record which changes affect supported mechanics. Keep the old reference outputs until the new run is explained.

For each relevant fix, link the commit, describe the failing scenario in game terms and reproduce it locally. Compare the old and new upstream results against a real fight where possible. Write a focused Rust test, implement the behavior in the appropriate local module, then rerun the paired corpus. Record the decision to adopt, defer or reject the change and why. A performance-only change should preserve results across worker counts and repeated runs.

For example, [47ce1788](https://github.com/qbisi/mechcore/commit/47ce17881eb86e1d90130c08839b7d54e696a88f) corrected reuse of target searches when facing or firing arc differed. A local regression case can hold range and target positions constant, change facing and arc independently, and compare cached selection with fresh selection under serial and parallel execution. This becomes relevant when Tactibellum caches target searches. It is not evidence of an existing local bug.

## Tournament replay archive

The [mechcore-replay snapshot at 2b38fc5b](https://github.com/qbisi/mechcore-replay/tree/2b38fc5bf80a2fc5e98d5d5db18d4be7fdc0359d/tournaments) contains 2,562 distinct tournament filenames across 18 date and region directories. All 2,562 headers declare build `2.0.0.5.2340`. None qualify for the current-build evaluation. The archive contains 22,837 state segments and as many action segments, including opening decisions. These counts do not measure eligible fights.

The [collection notes](https://github.com/qbisi/mechcore-replay/blob/2b38fc5bf80a2fc5e98d5d5db18d4be7fdc0359d/README.md) describe converted multi-document YAML. Native GRBR files are absent from this tree. Documents may start late or end early. Validate round continuity and distinguish recorded decisions, final results and inferred fight outcomes before using a sample. A simulator verification pass can include skipped comparisons.

Use this historical corpus to study opening patterns, action sequences and candidate scenario diversity. Test any resulting hypotheses on current-build matches before using them in coaching. Keep historical distributions separate from current training, calibration and evaluation. Do not add a legacy parser to the app for this collection.

For a new snapshot, pin its commit, verify each YAML blob against the Git tree and inventory build headers before conversion. Keep the archive and per-file manifest outside the repository. Group repeated BattleIDs and overlapping captures together, then reserve entire events for evaluation. Check for overlap with local replays before anonymization. Keep names and raw IDs out of fixtures and reports. The engine's license statement covers a different repository.
