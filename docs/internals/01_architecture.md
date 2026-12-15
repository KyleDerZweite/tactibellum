# Architecture

Tactibellum is a desktop-first, local Mechabellum replay analyzer. See the [product boundaries and research plan](05_boundaries.md). One Rust code base builds a web client with Leptos and WebAssembly and a Linux-first desktop client with Tauri.

## Scope

- **Web client:** unit reference, counter tools and replay analysis. Replays are read in the browser and never uploaded.
- **Desktop client (Linux-first):** everything in the web client, plus read-only replay and `Player.log` watching, automatic Steam/Proton path discovery, live match status, a live board, and a local replay cache.

### Combat simulation and coaching

The design goal is to compare legal plays on the current game build. Allow one to five seconds per live decision, including opponent scenarios, candidate search and delivery to the UI. Measure individual fights for capacity planning. A mechanic can justify extra time when it improves fidelity in controlled fights or improves decisions on held-out boards.

The fast simulator groups squad members and models movement, targeting, projectiles, splash, towers and selected effects. Incendiary Bomb uses one terrain identity for both armies. Expired effects remain available for event lookup. It omits collisions, pathfinding and turning. Check [supplemental effects](../../data/sim-effects.json) against each new build. The [coaching roadmap](02_coaching.md) defines the replacement criteria for the simulator and surrogate, the live latency targets and the evidence required at each milestone.

Desktop and CLI call [pinned mechcore libraries](03_mechcore.md) through tb-combat. Simulator runs detailed baselines off the UI thread. Live and Simulator share native coaching search. Instant estimates and manual what-ifs retain the fast Rust path. See the [user guide](../simulator.md) and [round archive](../../data/corpus/README.md).

## Roadmap

| Phase | Milestone |
| --- | --- |
| 1. Core | The workspace builds natively and for wasm32. Replays reconstruct deployments and outcomes. Analysis is ported to `crates/core/analysis`. |
| 2. Interface | `crates/ui` provides the design system, the tactical board, and the wiki, counter and replay views. The web client works on desktop and mobile. |
| 3. Desktop | Tauri client, SQLite storage with JSONL export and deduplication, ingest with path discovery for Windows and Linux (Proton and Flatpak Steam), and the labeling review queue. |
| 4. Release | Native builds for Linux and Windows in CI, and a self-hosted web image. |
| 5. Coaching | [Staged evaluation, state reconstruction, simulation, decision search and coaching](02_coaching.md). |

The Linux release slice builds and signs an x86_64 AppImage. The desktop shell owns update checks and file replacement. See [Linux AppImage releases](../operations/01_appimage-release.md) for the release workflow and a local test feed.

The reader and catalog follow the current game build (2.1.0.2.2379 as of 2026-12-01). Builds 2367 and 2386 share the same format and IDs and are read with the 2379 catalog (verified on local replays). The reader also accepts historical build 2340 with a balance warning. The optional `tb-grbr` tournament feature parses the separate 2340 YAML format. The native CLI streams those records into [round JSONL](../operations/00_development.md#import-historical-tournaments). Other builds are rejected.

## Workspace

| Path | Crate | Contents | Status |
| --- | --- | --- | --- |
| `crates/core/domain` | `tb-domain` | Patch catalog, unit reference and wiki data, `MatchSnapshot` v2, unknown-ID report, salted pseudonyms | Done |
| `crates/core/grbr` | `tb-grbr` | `.grbr` reader, deployment reconstruction, fight outcomes, consistency checks | Done |
| `crates/core/board` | `tb-board` | Standard board geometry, sides, training-sample augmentation | Done |
| `crates/core/analysis` | `tb-analysis` | Round metrics, rules, counters, surrogate and scenario analysis | Active |
| `crates/coach/actions` | `tb-actions` | Decision inputs, placement, legal plays and shop contract | Active |
| `crates/coach/inference` | `tb-inference` | Purchase priors and contextual ranking | Active |
| `crates/coach/search` | `tb-search` | Paired comparisons, cache, deadlines and recommendation reports | Active |
| `crates/combat/api` | `tb-combat-api` | Evaluator contract and damage ordering | Active |
| `crates/combat/fast` | `tb-fast` | Approximate squad simulation for instant estimates | Active |
| `crates/combat/mechcore` | `tb-combat` | Native replay projection, snapshot adapters and detailed 1v1 simulation | Active |
| `crates/tools` | `tb-tools` | Native catalog generation, model training and engine benchmarks | Active |
| `crates/ui` | `tb-ui` | Shared Leptos interface components for web and desktop | In progress |
| `crates/ingest` | `tb-ingest` | Native: Linux Steam, Proton and Flatpak path discovery, replay scanning, SQLite snapshot storage, read-only `Player.log` tailing and file watching | Linux |
| `apps/web` | `tb-web` | Trunk build and Docker image, replay import, round roster, fight outcomes, rule findings and unknown IDs | Replay viewer |
| `apps/desktop` | `tb-desktop` | Tauri v2 client: hosts the web frontend and exposes `tb-ingest` discovery, replay listing and loading, and live watching over IPC | Linux, in progress |

Core crates have no filesystem, network or browser dependencies, and CI builds them for `wasm32-unknown-unknown`. Catalogs and model weights are embedded at compile time. The benchmark archives stay outside the app. The Rust analysis matched the former TypeScript implementation exactly on every fixture and on all unit pairs before the catalog moved to build 2379.

## Interface design

The web replay viewer uses a dieselpunk visual style. Warm steel panels, copper edges and diagonal cuts frame the controls and data. The entry view uses a large illustration. Analysis surfaces use quiet backgrounds with distinct colors and text labels for fight outcomes.

The first interface slice covers replay import, match analysis and a round roster. Roster cards use Mechabellum unit artwork and show up to three copies per squad, with the full member count from the build catalog. The roster summarizes composition. The tactical board shows recorded positions. Unknown unit IDs stay visible as text.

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

## Forecasts and counter ranking

[Replay analysis](../../crates/ui/src/lib.rs) can use a locally fitted model. The [live calculator](../../crates/core/analysis/src/live_calc.rs) and [Simulator](../../crates/core/analysis/src/simulator.rs) use the bundled checkpoint. Recalculating Analytics does not update those two paths. The current model combines twelve board features with simulated winner and remaining value, averaging simulation features over both player orders.

The calculator scores up to five unit and five tech alternatives after ranking. Their probability changes leave the original ranking in place. A suggestion can exceed available supply. See [current limitations and planned decisions](02_coaching.md).

## Live monitoring

The Counter tab works on web and desktop. Select unit portraits to build each army, and edit counts and levels in the selected squads. The calculator uses known positions and bought techs where available. Unplaced squads receive default positions. The live board can also supply estimated positions. During a live match the calculator uses the available match loadouts to rank counters and show which tech upgrades can be bought.

Counter ranking starts from each candidate's efficiency against the enemy army. Enemy units that punish a candidate subtract from its score. With an own army, answers to enemy units it already covers rank lower, more chaff ranks lower once chaff holds 30% of its value, and answers whose matrix placement suits the play style read from placed squads (front-heavy or flank and one-sided) get a 10% bonus. Answers that cost more than the remaining supply, counting the unlock for units neither fielded nor already unlocked, are halved and marked "Over budget". Without a known supply, titans before round 4 count as over budget.

On desktop, the Live tab is a three-column board. The left column is the unit selection panel. The center column holds the match status HUD (phase, round, ratings, reactor HP, specialist and starter pack) above the live board. The right column holds the counter results and opponent context: equipped techs, observed commander skill releases and per-round supply. The live board and Counter & Sim use your latest fight roster and the enemy's tracked purchases across the match. Both armies keep manual edits across live updates. Your fight roster confirms matching additions and removals, and you can remove manually added enemy squads in the editor. The Counter tab has a separate manual army editor.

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
