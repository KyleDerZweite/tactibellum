# Glossary

Core domain terms used across Tactibellum's crates, UI, and documentation.

| Term | Meaning |
| --- | --- |
| **`.grbr`** | Mechabellum replay file format. Either plain `BattleRecord` XML or a native binary wrapper containing UTF-8 XML. |
| **ReplayDocument** | Local source view with exact GRBR bytes, wrapper data, XML and typed field access. |
| **RawReplay** | Version-normalized records consumed by reconstruction. |
| **TMF** | Exchange tables with a restricted upload projection. Offline tools can create private archives that also contain original GRBR bytes. |
| **BattleRecord** | Root XML document inside a `.grbr` replay containing player round records, deployment actions, and match checkpoints. |
| **Build catalog** | Versioned game data bundled in `data/patches/latest.json` and `data/unit-reference/` (units, techs, specialists, starter packs). |
| **Deployment round** | Planning phase before a fight. Reconstructed from `playerData` checkpoints plus actions in source order through `PAD_FinishDeploy`. |
| **`LiveSession`** | Live match state produced by `tb-ingest` from `Player.log` and exposed to the desktop UI over Tauri IPC. |
| **`MatchSnapshot` v2** | Canonical, framework-free match representation in `tb-domain` produced from a `.grbr` replay. |
| **`map_faithful`** | Flag on augmented board samples (`tb-board`). `true` for 180° player-swap rotations; `false` for east-west mirrors that swap Energy Tower and Research Center. |
| **`Player.log`** | Unity runtime log written by the Mechabellum client. Tailed read-only by `tb-ingest` on desktop for live match status and opponent tracking. |
| **Reactor HP (`reactorCore`)** | Player health at the start of a round in 1v1 matches. In brawls, `reactorCore` counts score upward instead. |
| **Reinforcement card** | Round drop card (`1RRCLU…` / `3RRCLU…`) that spawns `C` squads of unit `U` at level `L` in round `RR`. |
| **Squad (`BoardUnit`)** | A deployable unit formation on the board (e.g., Crawlers, Marksman), with position, level, facing, XP, and tech upgrades. On the board it is `BoardUnit`; live UI representations are `LiveBoardSquad`/`LiveSquad`. |
| **Unit** | A catalog definition (`PatchUnit`, `CatalogEntry`), not a deployed formation. Use "Unit" for the type and "Squad" for an instance on the board. |
| **Unknown ID fallback** | Typed fallback representation in `tb-domain` so unrecognized unit/tech/specialist IDs remain visible instead of crashing parsing. |

## Forecasting and coaching

| Term | Meaning |
| --- | --- |
| **Round win probability** | Estimate that a side wins a decided 1v1 fight given the supplied board. The app does not show one; calibration is open work in `tactibellum-cloud`. Draws and mutual wins are excluded from training. |
| **Match / Round / Fight / Combat** | **Match** = `MatchSnapshot` (whole replay); **Round** = `RoundSnapshot` (planning phase plus its fight); **Fight** = one round's combat outcome (`FightResult`, `RoundOutcome`); **Combat** = simulation engines (`tb-combat`/Mechcore). `Battle*` stays only for raw replay fields such as `BattleInfo`/`battle_id`. |
| **Decision / Play / Recommendation** | **Decision** = `tb-actions::Decision` input state; **Play** = one legal candidate board; **Recommendation** = a ranked result (`tb-search::Recommendation` or `CounterRecommendation`). |
| **Side** | Board geometry uses `Side::{South, North}`; `blue`/`red` appears only at serialization and evaluator boundaries. |
| **Army value** | Total catalog value of an army. Live Insights compares both sides. |
| **Surrogate** | Private research model in `tactibellum-cloud` that estimates the outcome of one fight. The client does not run it. |
| **Calibration** | Agreement between probabilities and observed frequencies. Among comparable rounds assigned 70%, about seven in ten should be wins. |
| **Brier score** | Mean squared difference between a probability and a binary outcome. Lower is better. A constant 50% prediction scores 0.25. |
| **What-if delta** | Live compares the simulated damage margin against a saved board in HP. Positive values favor the active seat. |
| **Simulator** | Detailed Mechcore combat engine exposed through `tb-combat`; Live and Coach call it on desktop. |
| **Testing Grounds** | In-game mode for controlled fights. Desktop automation is planned. |
| **Opponent scenario** | One plausible enemy deployment consistent with what the player knew at decision time. |
| **Legal play** | A sequence of actions satisfying placement, supply, unlock, loadout and deployment rules at a particular decision point. |
| **Policy / value** | A policy proposes actions. A value estimate scores the expected future outcome from a state. Both are planned research areas. |
