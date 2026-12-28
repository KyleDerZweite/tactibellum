# Detailed combat

Desktop and CLI call the engine pinned in `crates/combat/mechcore/Cargo.toml`. Each fight starts from its own checkpoint and actions. If the last turn is incomplete, retry the complete prefix. For a snapshot fallback, rotate red coordinates by 180 degrees and flag the result as reconstructed.

The pin `6856f6bd` simulates game build 2409 (`2.2.0.0.2409`). It is the first upstream state that both carries the 2409 rules and reads the build's equipment commands. Desktop simulation and coaching always apply these rules, also to older replays.

There are two ways to a layout:

- **Commands.** `tb_combat::replay` lets the engine replay the recorded commands. It reads only the simulator's own build. Walls and card offers follow from the match seed, and their pools change between builds, so relabelling an older recording fails.
- **Board.** `tb_combat::from_snapshot` converts the board that `tb-grbr` reconstructs. Older builds, Replay Coach and Live use it. The round's checkpoint supplies what earlier rounds left behind: walls, tower levels, standing Shield Airdrops and standing Sticky Oil. Officers taken this round, unit-specific elite levels and specialist squads come from the reducer.

[`projection.rs`](../../crates/combat/mechcore/tests/projection.rs) settles every 2409 fixture round with recorded damage through both ways and requires the exact value. The [round archive](../../data/corpus/README.md) stores the 2409 result of every older round.

Three gaps remain in the board projection. A squad moved from one flank to the other carries no travelling state. A squad the player never placed has no position in the last round, and its layout is refused. A random item from Basic Equipment Specialist stays [unresolved](06_grbr.md#equipment-indices) in the last round.

## Boards for the game

`tb_combat::board_replay` writes one board as a replay file, so that a player can open it in the game and take over the replay there. **Whether the game accepts the file, and what a takeover starts with, is untested.** The interface marks the export as experimental until someone has checked it.

The file comes from the engine's layout writer. It covers units, levels, equipment, rotation, techs, officers, tower levels, devices, walls, skill releases and standing shields and oil for both sides. We change two things:

- Every squad stands on the board as the round opens. The engine's writer adds this round's purchases through commands, which a takeover at the start of the round might skip. Fights keep their result: [`board_replay.rs`](../../crates/combat/mechcore/tests/board_replay.rs) checks every 2409 fixture round with recorded damage.
- Reactor HP, unlocked units and the tech loadout are filled in.

The file differs from a recorded match in these points: earlier rounds are empty, there are no card offers, random states or squad experience, and supply is not the recorded amount. The game probably adds the round's income on top of 0 supply. Boards of older builds follow current rules.

The players are called `blue` and `red` and have the IDs 1 and 2. `ReplayDocument::is_generated` recognizes them and the engine's fixed battle ID. `parse_replay` refuses such files, the replay scan skips them by name, and the upload checks them as well. They never reach statistics, coaching data or an upload.

Other ways to get a board into the game:

| Way | Suited for | Assessment |
| --- | --- | --- |
| Original replay, jump to the round | Replay boards | Needs no file of ours if the player has the replay. Keeps card offers and economy. |
| Recorded replay cut after a round | Replay boards of someone else's match | Parses, but adds nothing over the original and needs anonymizing. Cannot hold a coach board. |
| Written single-round replay | Coach boards, and replay boards after deployment | Implemented. |
| Simulated input in Testing Grounds | Any board | [jtk18/mechabellum-rs](https://github.com/jtk18/mechabellum-rs) does it on Windows and macOS. Slow, tied to resolution and patch. Wayland needs the remote desktop portal with libei and the user's consent. |
| Placement guide with coordinates | Any board | No technical risk, but the player places everything by hand. The fallback if the game refuses the file. |

## Moving to ModPacks

Upstream `334c6b1b` no longer embeds a catalog. It loads the rules from a `ModPack` directory (`packs/mechabellum/`) into a `MechEngine`. We stay on `6856f6bd` for now. Two private modules in `crates/combat/mechcore/src/` prepare the move:

- `catalog.rs` owns access to the current catalog, economy, territory, build string, ID lookups, aliases and skill IDs.
- `engine.rs` owns every call into `mechcore-engine`.

Add new uses there, not in the other modules. Upstream changes, checked at `334c6b1b`:

| Pinned `6856f6bd` | `334c6b1b` and later | Changes in |
| --- | --- | --- |
| `CompiledCatalog::embedded()`, `current()` | One `MechEngine::load_pack` or `from_pack` per process, then `engine.catalog()` | `catalog.rs` |
| `Economy::embedded()` | `engine.catalog().economy` | `catalog.rs` |
| `CompiledCatalog::aliases()` | `engine.catalog().aliases` | `catalog.rs` |
| `mechcore_document::game_build()` | `engine.game_build()` | `catalog.rs` |
| `SHIELD_AIRDROP_SKILL`, our `STICKY_OIL_SKILL` | `catalog.bindings.standing_shield_skill`, `standing_oil_skill` | `catalog.rs`, `standing.rs` |
| Our `INTENSIVE_TRAINING_SKILL` | `catalog.bindings.training_skills` | `catalog.rs`, `adapter.rs` |
| `RANGE_ENHANCEMENT_SKILL`, `MOVEMENT_ENHANCEMENT_SKILL` (tests only) | Listed without names in `catalog.bindings.fight_visible_energy_tower_skills` | `catalog.rs`, tests |
| Free functions `preview_layout`, `project_match`, `fight_outcome`, `simulate_recording` | `MechEngine` methods of the same name. `project_match` no longer takes an economy | `engine.rs` |
| `outcome::read_expanded` | `MechEngine::read_outcome_expanded` | `engine.rs` |
| `upgrade::upgrade_match_stated_all_rounds` | `mechcore_document::migrate::adapt_match_all_rounds` | `lib.rs`, `planning.rs` |

Three points need work beyond these replacements:

- **Scope.** Document code reads a catalog that is active only on the current thread. Replay conversion, migration, layout parsing and serialization, `territory()` and the remaining free lookups need `CompiledCatalog::scope` or `MechEngine::scope` around them. This includes serde on `Deployment` and every worker thread.
- **Pack delivery.** The pack has to ship with the desktop app and CLI. Embedding it through `MechEngine::from_pack_json_with_behaviors` avoids a runtime path. A missing or invalid pack becomes a load error that the app has to report.
- **Results.** Upstream also changed simulation code. Follow the pin update steps below and compare fights before switching.

## Contributing to [qbisi/mechcore](https://github.com/qbisi/mechcore)

1. Preserve the failing layout, seed and recorded outcome. Compare the first divergent event.
2. Fix projection errors in Tactibellum. For combat rules or performance, contribute a minimal anonymized regression case and fix upstream. Use the [acceptance cases](04_engine_spec.md) to check behavior.
3. Update both pinned dependencies and the reference revision constant together. Rerun the same layouts and compare coverage, winners, damage and latency.

The engine still refuses a few tournament layouts. Keep refusals in coverage counts and recheck them when the engine changes.

The desktop app has no surrogate model. Combat estimates come from Mechcore, and the [purchase model](02_coaching.md#purchase-model) ranks purchases.

The [bundled catalog](../../data/patches/latest.json) describes the same build. Move both together, because a price shown from another build can differ from the one the engine charges.
