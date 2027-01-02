# Architecture

Tactibellum is a desktop-first, local Mechabellum replay analyzer. See the [product boundaries and research plan](05_boundaries.md). One Rust code base builds a web client with Leptos and WebAssembly and a desktop client with Tauri for Linux and Windows.

## Scope

- **Web client:** unit reference, counter tools and replay analysis (no fight engine). Replays stay on the device. Local snapshots contain player names and IDs. Opt-in contributions use the [TMF upload projection](tmf.md). Local corpus archives can contain the entire original file and must stay private.
- **Desktop client:** everything in the web client, plus read-only replay and `Player.log` watching, manual **Rescan** of local replay folders, automatic Steam, Proton, Flatpak and Windows registry path discovery, live match status, a live board, Mechcore combat simulation and coaching, a local replay cache, and an experimental [board export](03_mechcore.md#boards-for-the-game) that creates new replay files on request.

### Combat simulation and coaching

Live tracks the match and lets the player test counters. Replay Coach compares alternative plays on recorded 1v1 deployments. Replay search has a 30-second budget and can be cancelled.

Desktop runs the [pinned Mechcore engine](03_mechcore.md) through `tb-combat`. The browser has no fight engine. See [coaching](02_coaching.md) for what a projected duel and a play search cover.

## Roadmap

| Phase | Milestone |
| --- | --- |
| 1. Core | Done. The workspace builds natively and for wasm32. Replays reconstruct deployments and outcomes. Analysis lives in `crates/core/analysis`. |
| 2. Interface | Done for the current surfaces. `crates/ui` provides the design system, the tactical board, and the wiki, counter and replay views. The web client works on desktop and mobile. |
| 3. Desktop | Done for Linux and Windows builds. Tauri client, SQLite storage with JSONL export and deduplication, Proton, Flatpak and Windows registry discovery, 2v2 and FFA grouping, manual **Rescan** and the labeling review queue. Windows hardware QA is open. |
| 4. Release | Linux AppImage ships with signing and in-app updates. Windows NSIS builds in manual CI; hardware QA, signing and a public download are open. See the [Windows support plan](../operations/02_windows-release.md). |
| 5. Coaching | In progress. Desktop runs Mechcore counter previews in Live and play search in Replay. Calibrated round probabilities and opponent models are open. |

The Linux release slice builds and signs an x86_64 AppImage. The desktop shell owns update checks and file replacement. See [Linux AppImage releases](../operations/01_appimage-release.md) for the release workflow and a local test feed.

The current build is 2409. The reader also opens 2340, 2367, 2379 and 2386, which are deprecated: the app marks those matches and judges their fights by 2409 rules. The 2340 tournament YAML importer is separate. See [GRBR field coverage](06_grbr.md) for evidence and limitations.

## Next slices

1. Extend the GRBR inventory when new formats or unobserved mechanics appear.
2. Evaluate model calibration in `tactibellum-cloud` against held-out duels per build, including the [overconfidence fixture](../../fixtures/replays/overconfidence-2386.grbr).
3. Re-run `eval-latency` after engine or shortlist changes; the first native benchmark is recorded in [coaching](../internals/02_coaching.md#evaluation).
4. Windows hardware QA: title bar, log tailing, installer upgrade and uninstall, then the signing decision for a first installer download.
5. Compare simulated counter placements with recorded fights and quantify uncertainty from missing positions.


## Workspace

Use `cargo metadata --no-deps --format-version 1` for crate descriptions and `cargo tree -p tb-desktop --edges normal` for runtime dependencies. The desktop shell owns native integration, `apps/web` is the public WASM web client, and framework-free crates own game rules. Backend APIs, ML training and the separate website live in `tactibellum-cloud` (see [boundaries](05_boundaries.md)). Release builds consume only approved [models](../../models/).

## Interface layout

`crates/ui` holds the surfaces and pure view models. `apps/web` composes them, owns browser storage and talks to Tauri. Lint and naming rules are in [AGENTS.md](../../AGENTS.md).

| Path | Holds |
| --- | --- |
| `crates/ui/src/<surface>.rs` | One surface each: `dashboard`, `replay_workspace` (with `activity`, `tactics` and `board`), `live`, `counter`, `analytics`, `units` (armory) and `coach` |
| `crates/ui/src/viewmodel/` | Formatting and aggregation without Leptos, split by feature, tests next to the code |
| `crates/ui/src/components/` | Primitives used by several surfaces, such as `SegmentedFilter`, `EmptyState`, `UnitPortrait` and `ThemeSelect` |
| `crates/ui/src/i18n.rs` | Current language, `tr!` and the translation lookup |
| `apps/web/src/app.rs` | Wires stores and callbacks to the surfaces |
| `apps/web/src/replay_store.rs`, `navigation.rs`, `settings.rs`, `topbar.rs` | Loaded replays, the open surface, preferences and the page frame |
| `apps/web/styles/` | One stylesheet per surface plus `tokens`, `base`, `components` and `shell` |

`apps/web/index.html` links the stylesheets, and the link order is the cascade order: tokens, base, components, shell, then the surfaces. Each file names its owner module in the first line. `live` and `live-multiplayer` build on `counter` and `board`, so they come later.

Where something new belongs:

- **Surface:** a module in `crates/ui/src`, its view model in `viewmodel/`, an `ActiveView` variant in `navigation.rs`, a match arm in `app.rs`, a tab in `topbar.rs`, and a stylesheet linked after `components.css`.
- **Style:** the stylesheet of the surface that renders the markup, including its breakpoints. Colors, spacing and type come from `tokens.css`.
- **Shared component:** `components/` once three call sites render the same markup, with its rules in `components.css`. Until then, keep it in the surface's module.

## Languages

The interface is available in English and German. It follows the system language on first start, and Settings can override that. Unit, tech and item names stay English.

- Messages are written in English in the code. The English text is the lookup key, so a changed text loses its translation instead of showing an outdated one.
- `crates/ui` and `apps/web` use `tr!("Round {}", number)`.
- Core crates and the desktop shell stay English. They mark fixed strings with `tb_domain::msg!` and return `tb_domain::Text` (built with `text!`) for messages with arguments. The interface shows them with `i18n::translate` and `i18n::render`.
- `data/i18n/de/app.json` holds the messages from the code, `data/i18n/de/game.json` the translated tech notes, placement notes and counter reasons from `data/wiki` and `data/counters`.
- `cargo test -p tb-ui i18n` fails when a message has no translation, a translation is no longer used, or placeholders differ.

## Interface design

The web replay viewer uses a dieselpunk visual style. Warm steel panels, copper edges and diagonal cuts frame the controls and data. The entry view uses a large illustration. Analysis surfaces use quiet backgrounds with distinct colors and text labels for fight outcomes.

The first interface slice covers replay import, match analysis and a round roster. Roster cards use Mechabellum unit artwork and show up to three copies per squad, with the full member count from the build catalog. The roster summarizes composition. The tactical board shows recorded positions. Unknown unit IDs stay visible as text.

All 34 units of the current catalog ship a portrait under `apps/web/art/units`, and every surface uses the same `art/units/{id}.webp` path with a text fallback. Techs render as text rows: 121 unique tech names share no icon set. Any future icon set must be original or licensed, map by effect category, and keep the text fallback.

## Replay pipeline

1. `envelope` extracts the BattleRecord XML from plain files or the native binary wrapper. Files over 8 MiB, invalid UTF-8, DTDs and entity declarations are rejected.
2. `ReplayDocument` retains the source. Normalization produces `RawReplay`, including version-specific equipment and fight results. The local analysis path never requires TMF.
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

Counter ranking uses army composition, coverage, position, known techs, unlocks and remaining supply. Desktop users can place a suggested squad to run a projected duel. Full play search is available under Replay → Counters. Live Insights compares army values, squads, techs and reactor HP and gives no win probability.

## Live monitoring

The Counter tab works on web and desktop. Select unit portraits to build each army, and edit counts and levels in the selected squads. The calculator uses known positions and bought techs where available. Unplaced squads receive default positions. The live board can also supply estimated positions. During a live match the calculator uses the available match loadouts to rank counters and show which tech upgrades can be bought.

Counter ranking starts from each candidate's efficiency against the enemy army. Enemy units that punish a candidate subtract from its score. With an own army, answers to enemy units it already covers rank lower, more chaff ranks lower once chaff holds 30% of its value, and answers whose matrix placement suits the play style read from placed squads (front-heavy or flank and one-sided) get a 10% bonus. Answers that cost more than the remaining supply, counting the unlock for units neither fielded nor already unlocked, are halved and marked "Over budget". Without a known supply, titans before round 4 count as over budget.

On desktop, the Live tab is a three-column board. The left column is the unit selection panel. The center column holds the match status HUD (phase, round, ratings, reactor HP, specialist and starter pack) above the live board. The right column holds the counter results and opponent context: equipped techs, observed commander skill releases and per-round supply. The live board and Counter & Sim use your latest fight roster and the enemy's tracked purchases across the match. Both armies keep manual edits across live updates. Your fight roster confirms matching additions and removals, and you can remove manually added enemy squads in the editor. The Counter tab has a separate manual army editor. In multiplayer, Live and Replay group 2v2 players by team and show 4 human seats in FFA (adding the central AI seat only when observed); coaching remains 1v1 duel-only.

The local `Player.log` and `Player-prev.log` examined on 2026-12-06 covered three 1v1 matches and 26 rounds on game build `2.1.0.3.2386`. `ResponseEnterStage` included both players' tech loadouts. Five paired 1v1 replays on that build showed that the state-1 stage response carries base reactor HP before selection. On builds `2.1.0.3.2386` and `2.2.0.0.2409`, Live fills in confirmed specialists from the 1v1 draft log at the start of round 1 deployment. You can set or override a specialist in the dropdown. The draft log also confirms each player's starter pack. Live computes exact starting reactor HP from the pre-selection base plus the specialist and starter-pack catalog modifiers, then subtracts reported fight damage. Later stage HP is displayed as reported.

The desktop client keeps MMR and queue type per battle and player from `Player.log` and `Player-prev.log` in `match-ratings.json`, so ranked and casual labels survive log rotation and restarts. Replays without a known queue appear only under the All queue filter and stay out of the ranked and casual win rates.

The Armory compares the saved loadout with the techs equipped in the game (`LiveSession.hangar`). The watcher reads the current `Player.log` from the start, so this data returns after an app restart. It is empty between a game start and the next login. The saved loadout changes only when the player edits it or takes the game's selection over.

`Player.log` parsing also records:

- Your squads per completed round from fight reports, with board position, level, XP, buy cost and facing.
- Opponent purchases and upgrades during deployment. `RollBack` undoes the opponent's most recent operation in the current round, including untracked ones such as moves. The `PushPlayerStatus` batch at the end of deployment replaces the round's observed operations.
- Opponent equipped techs from `ResponseEnterStage`, commander skill releases with their target positions, and opening and remaining supply per round.

The logs contained no complete opponent starting board. The game saved the `.grbr` replay after the match.

### Loadout checklist

On desktop, the Armory opens a checklist of the units whose techs in the game differ from the saved loadout. The player makes the changes in the game, and a unit is ticked off when `LiveSession.hangar` contains every wanted tech. The game log records the change request, not a server reply.

A running checklist follows the saved loadout. Units that differ later are added, and units removed from the loadout disappear. Progress survives a tab change but not an app restart. **Keep on top** asks the window manager to keep the window above others. Windows and X11 support this, and the AppImage runs through XWayland. Native Wayland has no such request, so the app reports that the window did not stay on top. The setting ends when the checklist view closes.

## Board and augmentation

Coordinates are replay metres with the origin at the board centre, x to the east and y to the north. The four towers are point-symmetric. Swapping players is therefore a 180° rotation, which keeps every tower kind in place. Mirroring east and west swaps each side's Energy Tower and Research Center, so mirrored samples are flagged with `map_faithful() == false` and can be excluded from training.

## Tech notes and effects

Every catalog tech needs a pick note in [tech-notes.json](../../data/wiki/tech-notes.json), and a test in `tb-domain` enforces that. Stat changes come from `techEffects` in the [unit reference](../../data/unit-reference/2.2.0.0.2409.json), which `tb-tools` extracts from the game files. The Armory shows both. The public guides live on the website, see [Boundaries](05_boundaries.md).

## Catalog updates

`tb-tools export` runs AssetRipper on a minimal copy of the installed game (about 1 GB of the 16 GB install) under a memory limit and writes its data objects as JSON. `tb-tools catalog` turns that export into `data/patches/latest.json` and the unit reference. Game values come from the export; unit roles and tech-added roles are project heuristics carried over by ID, and new IDs are reported for review. Rebuild the tech guide after a catalog update.

## Privacy

Replays are read on the device. Snapshots keep player names and IDs because the viewer shows them. Exports must replace player IDs, names and match IDs with `Salt::pseudonym`, an HMAC-SHA256 keyed with a salt the collector chooses.
