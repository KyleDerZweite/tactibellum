# Architecture

Tactibellum is a desktop-first, local Mechabellum replay analyzer. See the [product boundaries and research plan](05_boundaries.md). One Rust code base builds a web client with Leptos and WebAssembly and a desktop client with Tauri for Linux and Windows.

## Scope

- **Web client:** unit reference, counter tools and replay analysis (no fight engine). Replays are read in the browser and never uploaded.
- **Desktop client:** everything in the web client, plus read-only replay and `Player.log` watching, manual **Rescan** of local replay folders, automatic Steam, Proton, Flatpak and Windows registry path discovery, live match status, a live board, Mechcore combat simulation and coaching, and a local replay cache.

### Combat simulation and coaching

The design goal is to compare legal plays on the current game build. Allow one to five seconds per live decision, including opponent scenarios, candidate search and delivery to the UI. Measure individual fights for capacity planning. A mechanic can justify extra time when it improves fidelity in controlled fights or improves decisions on held-out boards.

Active app simulation is Mechcore-only on desktop (web has no fight engine). Desktop and CLI call [pinned mechcore libraries](03_mechcore.md) through `tb-combat`: **Live** automatically runs projected 1v1 simulations with loading and retry, and **Coach** compares 1v1 plays via native Mechcore runs. The legacy fast simulator and surrogate were removed. Live Insights shows a transparent army-value fallback with a `~50 %` accuracy hint until the neural surrogate v3 ships. What-if scenario editing is planned inside the Replay view. See the [coaching roadmap](02_coaching.md) and [round archive](../../data/corpus/README.md).

## Roadmap

| Phase | Milestone |
| --- | --- |
| 1. Core | Done. The workspace builds natively and for wasm32. Replays reconstruct deployments and outcomes. Analysis lives in `crates/core/analysis`. |
| 2. Interface | Done for the current surfaces. `crates/ui` provides the design system, the tactical board, and the wiki, counter and replay views. The web client works on desktop and mobile. |
| 3. Desktop | Done for Linux and Windows builds. Tauri client, SQLite storage with JSONL export and deduplication, Proton, Flatpak and Windows registry discovery, 2v2 and FFA grouping, manual **Rescan** and the labeling review queue. Windows hardware QA is open. |
| 4. Release | Linux AppImage ships with signing and in-app updates. Windows NSIS builds in manual CI; hardware QA, signing and a public download are open. See the [Windows support plan](../operations/02_windows-release.md). |
| 5. Coaching | In progress. Mechcore-only Live and Coach run on desktop. Calibrated round probabilities and opponent models are open. |

The Linux release slice builds and signs an x86_64 AppImage. The desktop shell owns update checks and file replacement. See [Linux AppImage releases](../operations/01_appimage-release.md) for the release workflow and a local test feed.

The reader and catalog follow the current game build (2.1.0.2.2379 as of 2026-12-01). Builds 2367 and 2386 share the same format and IDs and are read with the 2379 catalog (verified on local replays). The reader also accepts historical build 2340 with a balance warning. The optional `tb-grbr` tournament feature parses the separate 2340 YAML format. The native CLI streams those records into [round JSONL](../operations/00_development.md#import-historical-tournaments). Other builds are rejected.

## Next slices

1. Release 0.1.5 with the AppImage restart fix, multiplayer grouping and Mechcore-only simulation. Run the [AppImage smoke checklist](../operations/01_appimage-release.md) before tagging.
2. Replace the transparent army-value fallback with a calibrated estimate that reports its evidence once neural surrogate v3 beats the recorded-round baseline on held-out 2386 duels. The [overconfidence fixture](../../fixtures/replays/overconfidence-2386.grbr) keeps the historical failure case available for replay tests.
3. Re-run `eval-latency` after engine or shortlist changes; the first native benchmark is recorded in [coaching](../internals/02_coaching.md#evaluation).
4. Windows hardware QA: title bar, log tailing, installer upgrade and uninstall, then the signing decision for a first installer download.
5. Publish the armory tech guide as static pages so search traffic reaches the reference without the fight engine.
6. Give each surface one glanceable answer: a round diff strip on Replay, a next-play card on Live, and a damage margin with an uncertainty band instead of a bare percentage.


## Workspace

Use `cargo metadata --no-deps --format-version 1` for crate descriptions and `cargo tree -p tb-desktop --edges normal` for runtime dependencies. The desktop shell owns native integration, the shared client owns interaction, and framework-free crates own game rules. Public [Lab](../../lab/) keeps only offline coaching/opponent evaluation scripts. Private ML/training and experiments live in `tactibellum-cloud`; release builds use only approved [models](../../models/).

## Interface design

The web replay viewer uses a dieselpunk visual style. Warm steel panels, copper edges and diagonal cuts frame the controls and data. The entry view uses a large illustration. Analysis surfaces use quiet backgrounds with distinct colors and text labels for fight outcomes.

The first interface slice covers replay import, match analysis and a round roster. Roster cards use Mechabellum unit artwork and show up to three copies per squad, with the full member count from the build catalog. The roster summarizes composition. The tactical board shows recorded positions. Unknown unit IDs stay visible as text.

All 34 units of the current catalog ship a portrait under `apps/web/art/units`, and every surface uses the same `art/units/{id}.webp` path with a text fallback. Techs render as text rows: 121 unique tech names share no icon set. Any future icon set must be original or licensed, map by effect category, and keep the text fallback.

## Replay pipeline

1. `envelope` extracts the BattleRecord XML from plain files or the native binary wrapper. Files over 8 MiB, invalid UTF-8, DTDs and entity declarations are rejected.
2. `raw` reads player round records, actions and match checkpoints without interpreting them.
3. `reduce` rebuilds each player's board per round. `playerData` is the start-of-round checkpoint. Actions apply in source order through `PAD_FinishDeploy`, including undo, reinforcement drops and Field Recovery sales. Its output matched the former TypeScript reducer field for field on every fixture.
4. `outcome` reads per-round fight results, reactor HP and damage, and the match result.
5. `validate` lists consistency problems. Real replays have none. Problem details name players by position, never by name or ID.

## Recorded outcomes

These facts hold for all 50 local build 2379 replays checked on 2026-12-01 (48 1v1, 2 brawls):

- Every round record repeats the full `roundFightResult` list, one `Win`, `Lose` or `Deuce` per fight. `preRoundFightResult` reads `Win` for both players and is ignored.
- `reactorCore` in a round record is the reactor HP at the start of that round. In 1v1 a lost fight lowers it and a won fight does not. In brawls it counts score upward, so the HP checks apply to 1v1 only.
- A draw reads `Deuce` for both players and costs both reactors HP. When that loss empties one reactor, its player reads `Lose`, the survivor reads `Deuce`, and the survivor wins the match.
- Match checkpoint `r + 1` holds the fight report of round `r`. Its `Reports` follow player order, and `Score` is the reactor damage that player dealt. It equals the opponent's HP loss.
- Reinforcement cards `1RRCLU…` and `3RRCLU…` drop `C` squads of unit `U` at level `L` in round `RR`.

A player who sends `PAD_GiveUp` before finishing deployment in the last round loses, and that round has no fight.

Outcomes are the primary label source for datasets.

## Counter ranking and live simulation

Counter ranking runs on web and desktop from matchup coverage, army composition and supply without an active fight engine or UI model fitting. On desktop, Live automatically runs projected 1v1 Mechcore simulations with loading and retry, and Coach ranks plays via native comparisons. Live Insights uses the transparent army-value fallback until neural surrogate v3 ships. See [current limitations and planned decisions](02_coaching.md).

## Live monitoring

The Counter tab works on web and desktop. Select unit portraits to build each army, and edit counts and levels in the selected squads. The calculator uses known positions and bought techs where available. Unplaced squads receive default positions. The live board can also supply estimated positions. During a live match the calculator uses the available match loadouts to rank counters and show which tech upgrades can be bought.

Counter ranking starts from each candidate's efficiency against the enemy army. Enemy units that punish a candidate subtract from its score. With an own army, answers to enemy units it already covers rank lower, more chaff ranks lower once chaff holds 30% of its value, and answers whose matrix placement suits the play style read from placed squads (front-heavy or flank and one-sided) get a 10% bonus. Answers that cost more than the remaining supply, counting the unlock for units neither fielded nor already unlocked, are halved and marked "Over budget". Without a known supply, titans before round 4 count as over budget.

On desktop, the Live tab is a three-column board. The left column is the unit selection panel. The center column holds the match status HUD (phase, round, ratings, reactor HP, specialist and starter pack) above the live board. The right column holds the counter results and opponent context: equipped techs, observed commander skill releases and per-round supply. The live board and Counter & Sim use your latest fight roster and the enemy's tracked purchases across the match. Both armies keep manual edits across live updates. Your fight roster confirms matching additions and removals, and you can remove manually added enemy squads in the editor. The Counter tab has a separate manual army editor. In multiplayer, Live and Replay group 2v2 players by team and show 4 human seats in FFA (adding the central AI seat only when observed); coaching remains 1v1 duel-only.

The local `Player.log` and `Player-prev.log` examined on 2026-12-06 covered three 1v1 matches and 26 rounds on game build `2.1.0.3.2386`. `ResponseEnterStage` included both players' tech loadouts. Five paired 1v1 replays on that build showed that the state-1 stage response carries base reactor HP before selection. On build `2.1.0.3.2386`, Live fills in confirmed specialists from the 1v1 draft log at the start of round 1 deployment. You can set or override a specialist in the dropdown. The draft log also confirms each player's starter pack. Live computes exact starting reactor HP from the pre-selection base plus the specialist and starter-pack catalog modifiers, then subtracts reported fight damage. Later stage HP is displayed as reported.

The desktop client keeps MMR and queue type per battle and player from `Player.log` and `Player-prev.log` in `match-ratings.json`, so ranked and casual labels survive log rotation and restarts. Replays without a known queue appear only under the All queue filter and stay out of the ranked and casual win rates.

`Player.log` parsing also records:

- Your squads per completed round from fight reports, with board position, level, XP, buy cost and facing.
- Opponent purchases and upgrades during deployment. `RollBack` undoes the opponent's most recent operation in the current round, including untracked ones such as moves. The `PushPlayerStatus` batch at the end of deployment replaces the round's observed operations.
- Opponent equipped techs from `ResponseEnterStage`, commander skill releases with their target positions, and opening and remaining supply per round.

The logs contained no complete opponent starting board. The game saved the `.grbr` replay after the match.

## Board and augmentation

Coordinates are replay metres with the origin at the board centre, x to the east and y to the north. The four towers are point-symmetric. Swapping players is therefore a 180° rotation, which keeps every tower kind in place. Mirroring east and west swaps each side's Energy Tower and Research Center, so mirrored samples are flagged with `map_faithful() == false` and can be excluded from training.

## Catalog updates

`tb-tools export` runs AssetRipper on a minimal copy of the installed game (about 1 GB of the 16 GB install) under a memory limit and writes its data objects as JSON. `tb-tools catalog` turns that export into `data/patches/latest.json` and the unit reference. Game values come from the export; unit roles and tech-added roles are project heuristics carried over by ID, and new IDs are reported for review.

## Privacy

Replays are read on the device. Snapshots keep player names and IDs because the viewer shows them. Exports must replace player IDs, names and match IDs with `Salt::pseudonym`, an HMAC-SHA256 keyed with a salt the collector chooses.
