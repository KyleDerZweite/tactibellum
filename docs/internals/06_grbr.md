# GRBR source and field coverage

Local analysis starts with GRBR. Web and desktop call `tb_grbr::parse_replay` to normalize and reconstruct a snapshot. Call `ReplayDocument::parse` to inspect the source before that conversion. It borrows the input bytes and exposes the original envelope, exact extracted XML and an ordered element tree. The element tree uses local names. Use `visit_fields` for namespace-qualified attribute and element paths. Repeated occurrences are visited separately. Only the inventory deduplicates paths.

`normalize` preserves the document for further inspection. `into_normalized` consumes it to save memory. Normalization assigns default teams, orders rounds and resolves version-specific results and equipment. Derived values belong to the normalized view. Source visitors retain unfamiliar paths as `Unknown`, malformed scalar values as `Invalid` and empty fields as `Empty`. The binary wrapper is retained verbatim. `wrapper()` reads the observed GameRiver.Replay binary layout, including the battle ID, version, seat, map, .NET creation time and player IDs and names. The bounded reader accepts only the expected record types. Other layouts remain available as bytes.

## Fixture evidence

| Build | Format family | Files | Observed paths |
| --- | --- | ---: | ---: |
| 2340 | Modern 2379 | 1 | 254 |
| 2367 | Modern 2379 | 1 | 266 |
| 2379 | Modern 2379 | 5 | 278 |
| 2386 | Modern 2379 | 2 | 359 |
| 2409 | Cumulative results and equipment indices | 3 | 297 |

The twelve fixtures exercise all 417 paths in the [type registry](../../crates/core/grbr/src/fields.tsv). CI compares the union against the registry, checks the per-build inventory and rejects unknown or invalid values. A path can occur in several builds. Coverage describes the observed wire format. It cannot prove the meaning of every flag or exclude new paths in other matches.

## How to interpret a purchase level

A checkpoint records a squad at the start of a round. Apply deployment commands in order after resolving rollbacks. A regular purchase starts at level 1. Elite Specialist (20032) raises every purchase to level 2. An elite officer such as Elite Mustang (30703) raises only its own unit, to level 2, or 5 for Elite Crawler (31002). The highest matching level applies. Officers count from the moment their card is taken, before the next checkpoint lists them. Elite Recruitment (tower skill 4) adds one level to subsequent purchases for the rest of the round. Keep the resulting level across rounds and reset the shop bonus. Earlier squads and reinforcement drops retain their own levels.

In a build 2409 duel, the player rolled back a purchase, activated skill 4 and bought unit 32 at squad index 18 in round 5. The live log calls these operations `ActiveBuildSkill` and `BuyCard`. GRBR calls them `PAD_ActiveEnergyTowerSkill` and `PAD_BuyUnit`. Replaying both sequences produced level 2 before combat and again in round 6. The six-round comparison matched 81 own squads, 81 enemy unit/level pairs and 81 enemy unit/position pairs. These are multiset comparisons within one match.

The [pinned engine](03_mechcore.md) models the shop change in its transition logic. [ShotgunCrocodile](https://github.com/ShotgunCrocodile/mechabellum_replay_parser/blob/HEAD/src/mechabellum_replay_parser/__init__.py) also maps skill 4 to Elite Recruit. [jtk18](https://github.com/jtk18/mechabellum-rs/blob/HEAD/crates/mechabellum/src/replays/final_round.rs) distinguishes purchased upgrades from starting levels. Use a single-action regression test and recorded checkpoints to check behavior before inferring semantics from another parser.

## Specialist squads

Five opening specialists deliver a squad as a fixed round opens: Marksman (20029, round 2, level 3), Sabertooth (20036, round 3), Fire Badger (20038, round 3), Rhino (20033, round 4, level 2) and Typhoon (20039, round 4). No command records the delivery. The squad takes the checkpoint's `unitIndex`, and every later purchase in the round shifts by one. In 78 deliveries across local replays from builds 2331 to 2409, 71 match the next checkpoint by index, unit and level. The other seven were not examined individually. A squad sold or upgraded in the same round would look like this.

## Equipment indices

Build 2409 equips by `EIDX`, an index into the player's equipment list, instead of an item ID. The next checkpoint normally names the item. The last round has none, so the parser continues the allocation at the checkpoint's `equipmentIndex`: first the officers' round-opening items, then the reinforcement card. Cards 10524, 10525 and 10526 hand out three copies of 13030521, 13030522 and 13030523. An item card hands out itself. An index that a checkpoint lists always wins over this rule.

In the equipment fixture this resolves `eidx:0`, `eidx:1` and `eidx:2` in round 10: 13030521 for the first seat and 13030007 for index 0 of the second. `eidx:16` in round 12 of the reversal fixture stays a typed unknown. Basic Equipment Specialist (10015) drew it from the player's random stream, which only the engine reproduces. Its own command projection reports Basic Laser Sight.

## Local field triage

A local sample of 153 files covered builds 2379, 2386 and 2409. Of 417 paths, 234 had one observed value including empty containers, 23 varied only across files and 160 varied within at least one match. Twelve paths appeared only outside normal duels. Repeated fields can vary between squads in the same round. Treat these numbers as sampling evidence. Preserve raw values until a consumer needs a verified interpretation.

Run the following from the repository root on trusted local files. The JSON Lines report contains private values. Keep it outside the repository. Each row gives the occurrence count, file count, number of files with internal variation, distinct count and ten most frequent values globally or by build and mode. Use `--all-values` for the full histogram.

```sh
umask 077
cargo build -p tb-grbr --example anonymize
python3 crates/core/grbr/examples/triage.py "$TB_REPLAY_DIR" --export "$HOME/grbr-candidates" > "$HOME/grbr-local.jsonl"
```

The optional export requires a new directory. It greedily picks the replay adding the most uncovered registered paths, anonymizes it and resets creation time. The 2386 snapshot added 105 paths and the 2379 survival match added 12. An empty directory means no available file adds coverage. Check candidates for identifying data before adding them. New paths need a registry entry first.

Run the inventory from the repository root with the following command.

```sh
cargo run -p tb-grbr --example field_inventory -- fixtures/replays/*.grbr fixtures/replays/2409/*.grbr
cargo test -p tb-grbr --test document
```

Pass `--audit` before the filenames to include wire type coverage and wrapper status. Compare the default output with [the build inventory](../../fixtures/grbr-fields.tsv). Check new paths against anonymized samples, add their types and update the inventory together. The integration test checks every occurrence for unknown and invalid values. Keep untrusted namespace URIs and private path names local when investigating external files. Add no new upload field without reviewing [TMF projection](tmf.md).
