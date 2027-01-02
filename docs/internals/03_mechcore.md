# Detailed combat

Desktop and CLI call the engine pinned in `crates/combat/mechcore/Cargo.toml`. Each fight starts from its own checkpoint and actions. If the last turn is incomplete, retry the complete prefix. For a snapshot fallback, rotate red coordinates by 180 degrees and flag the result as reconstructed.

The engine contains no game data. Its rules come from the bundled [rule pack](#rule-pack) for game build 2409 (`2.2.0.0.2409`). Desktop simulation and coaching always apply these rules, also to older replays.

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

## Rule pack

| Part | Version |
| --- | --- |
| Engine | [`qbisi/mechcore`](https://github.com/qbisi/mechcore) `30eaeb0b3092767bd58626e00ab7d4fa079ef0de` |
| Rules | [`qbisi/mechpacks`](https://github.com/qbisi/mechpacks) release [`mechabellum-v2.2.0.0.2409`](https://github.com/qbisi/mechpacks/releases/tag/mechabellum-v2.2.0.0.2409) |
| Archive SHA-256 | `ef9552cf96c396c9fd6168d24c1bae5bf842c09ad6dae3d4348decab477a91a7` |
| Rule fingerprint (BLAKE3) | `dc8310e4c1bad7947a693c417c21c9a723382a4c2cb7e733074cf106f15f154d` |

The unmodified archive is in [`crates/combat/mechcore/packs/`](../../crates/combat/mechcore/packs/README.md) and compiled into `tb-combat`, so the app needs no pack file at runtime. Three private modules own the access:

- `pack.rs` builds one `MechEngine` per process from the archive and refuses it if the fingerprint differs from the published one.
- `catalog.rs` reads the catalog, economy, territory, build string, ID lookups, aliases and the skill IDs in `catalog.bindings`. It also provides the catalog scope.
- `engine.rs` calls the `MechEngine` methods.

### Why not the latest engine

The pin is the commit in `MECHCORE_REV` of `mechpacks`, the engine that repository checks its published pack against. We checked `334c6b1b` and did not use it:

- It requires a `data/skills.json` shard that the released archive does not have, so the archive does not load.
- Since `8720484c`, upstream has been moving mechanics such as Reactive Armor, cloaking and siege mode from engine code into `behaviors` files. The released pack has none. Engines between that commit and the new shard can load the archive but would be missing those rules.
- No released pack matches it. The `mechpacks` default branch has carried a restructured pack with `behaviors` since 2027-01-01, but its `MECHCORE_REV` still names `30eaeb0b` and the only release is the archive above.

`30eaeb0b` predates `ModPack::load_mpack_bytes` and reads `.mpack` files from disk only. `pack.rs` therefore assembles the shards, aliases and retired cards in memory and passes them to `MechEngine::from_pack_json`. Once `mechpacks` releases a pack with `behaviors`, update the engine and the pack together and replace this code with `ModPack::load_mpack_bytes`.

### Catalog scope

Document code reads a catalog that is active only on the current thread. Replay conversion, migration, deployment transitions, parsing and serialization fail or panic without it. `tb-combat` functions and the serialization of `Deployment` open the scope themselves, on any thread. Code that serializes, parses or queries engine types re-exported by `tb_combat::planning` must run inside `tb_combat::scope`. The TMF decision export and `plan_audit` do this.

### Results after the update

A sample of 500 rounds from the [round archive](../../data/corpus/README.md) (every 4th local and every 80th tournament row) gives the same status and damage as the previous pin `6856f6bd`. The full archive was not simulated again, and its rows still name `6856f6bd` as their `revision`.

## Contributing to [qbisi/mechcore](https://github.com/qbisi/mechcore)

1. Preserve the failing layout, seed and recorded outcome. Compare the first divergent event.
2. Fix projection errors in Tactibellum. For combat rules or performance, contribute a minimal anonymized regression case and fix upstream. Use the [acceptance cases](04_engine_spec.md) to check behavior.
3. Update both pinned dependencies, the reference revision constant and the [rule pack](#rule-pack) together. Rerun the same layouts and compare coverage, winners, damage and latency.

The engine still refuses a few tournament layouts. Keep refusals in coverage counts and recheck them when the engine changes.

The desktop app has no surrogate model. Combat estimates come from Mechcore, and the [purchase model](02_coaching.md#purchase-model) ranks purchases.

The [bundled catalog](../../data/patches/latest.json) describes the same build. Move both together, because a price shown from another build can differ from the one the engine charges.
