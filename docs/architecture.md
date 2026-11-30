# Architecture

Tactibellum is a local-first Mechabellum replay analyzer. One Rust code base builds a web client with Leptos and WebAssembly and, later, a desktop client for Windows and Linux with Tauri.

## Scope

- **Web client:** unit reference, counter tools and replay analysis. Replays are read in the browser and never uploaded.
- **Desktop client:** everything in the web client, plus replay and `Player.log` watching, automatic round labeling with a review queue, local SQLite storage, and dataset export for training an outcome model later.
- **Out of scope for now:** model training, a battle simulator, reinforcement learning, LLM coaching, and anything that modifies the game or its memory. Ingest stays read-only.

## Roadmap

| Phase | Milestone |
| --- | --- |
| 1. Core | The workspace builds natively and for wasm32. Replays reconstruct deployments and outcomes. Analysis is ported to `crates/core/analysis`. |
| 2. Interface | `crates/ui` provides the design system, the tactical board, and the wiki, counter and replay views. The web client works on desktop and mobile. |
| 3. Desktop | Tauri client, SQLite storage with JSONL export and deduplication, ingest with path discovery for Windows and Linux (Proton and Flatpak Steam), and the labeling review queue. |
| 4. Release | Native builds for Linux and Windows in CI, and a self-hosted web image. |

The React app, its analysis code and GitHub Pages were removed when the Rust core landed. The TypeScript analysis to port in Phase 1 (economy, rules, counters, damage breakpoints, timing, share links) is in `src/core/` at commit `b589269`.

## Workspace

| Path | Crate | Contents | State (2026-11-30) |
| --- | --- | --- | --- |
| `crates/core/domain` | `tb-domain` | Patch catalog, unit reference and wiki data, `MatchSnapshot` v2, unknown-ID report, salted pseudonyms | Done |
| `crates/core/grbr` | `tb-grbr` | `.grbr` reader, deployment reconstruction, fight outcomes, consistency checks | Done |
| `crates/core/board` | `tb-board` | Standard board geometry, sides, training-sample augmentation | Done |
| `crates/core/analysis` | | Economy, rules, counters, damage breakpoints, timing, share links | Phase 1 |
| `crates/core/ml_features` | | Deterministic feature vectors for an outcome model | Later |
| `crates/ui` | | Shared Leptos interface with `web` and `desktop` features | Phase 2 |
| `crates/storage`, `crates/ingest` | | Native SQLite storage, export, replay and log watching | Phase 3 |
| `crates/ml-inference` | | `OutcomePredictor` trait with a heuristic stand-in | Phase 3 |
| `apps/web` | `tb-web` | Trunk build and Docker image. It currently reads one replay and shows rounds, outcomes and unknown IDs | Placeholder |
| `apps/desktop` | | Tauri v2 client | Phase 3 |

Core crates have no filesystem, network or browser dependencies, and CI builds them for `wasm32-unknown-unknown`. The bundled data in `data/` is embedded at compile time.

## Replay pipeline

1. `envelope` extracts the BattleRecord XML from plain files or the native binary wrapper. Files over 8 MiB, invalid UTF-8, DTDs and entity declarations are rejected.
2. `raw` reads player round records, actions and match checkpoints without interpreting them.
3. `reduce` rebuilds each player's board per round. `playerData` is the start-of-round checkpoint. Actions apply in source order through `PAD_FinishDeploy`, including undo, reinforcement drops and Field Recovery sales. Its output matched the former TypeScript reducer field for field on every fixture.
4. `outcome` reads per-round fight results, reactor HP and damage, and the match result.
5. `validate` lists consistency problems. Real replays have none. Problem details name players by position, never by name or ID.

## Recorded outcomes

These facts hold for every real fixture (builds 1425, 1503, 2324, 2340 and 2379):

- From build 2340, every round record repeats the full `roundFightResult` list, one `Win`, `Lose` or `Deuce` per fight. `preRoundFightResult` then reads `Win` for both players and is ignored.
- Before build 2340, the next round record's `preRoundFightResult` holds the previous fight's result, so the last fight of a match has no recorded result.
- `reactorCore` in a round record is the reactor HP at the start of that round. A lost fight lowers it and a won fight does not.
- Match checkpoint `r + 1` holds the fight report of round `r`. Its `Reports` follow player order, and `Score` is the reactor damage that player dealt. It equals the opponent's HP loss.

Two cases have no real fixture yet, and the reader accepts them as follows. A fight where every unit dies reads `Win` for both players and costs neither reactor HP. A player who sends `PAD_GiveUp` before finishing deployment in the last round loses, and that round has no fight.

Outcomes are the primary label source for datasets. `Player.log` will add live state and rating in Phase 3.

## Board and augmentation

Coordinates are replay metres with the origin at the board centre, x to the east and y to the north. The four towers are point-symmetric. Swapping players is therefore a 180° rotation, which keeps every tower kind in place. Mirroring east and west swaps each side's Energy Tower and Research Center, so mirrored samples are flagged with `map_faithful() == false` and can be excluded from training.

## Privacy

Replays are read on the device. Snapshots keep player names and IDs because the viewer shows them. Exports must replace player IDs, names and match IDs with `Salt::pseudonym`, an HMAC-SHA256 keyed with a salt the collector chooses.
