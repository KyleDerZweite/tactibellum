# Tactibellum project specification

## Product scope

Tactibellum is a static, local-first analysis board and viewer for Mechabellum. Users can arrange units on the standard 1v1 map, import deployment rounds from a local replay, compare economy and positioning, and inspect a unit reference and counter report. Share links carry scenario or counter inputs and the catalog version in the URL fragment. Replay files and player data stay on the device.

The planner estimates straight-line arrival and range entry. Damage breakpoints model attacks against a stationary target. Full battle simulation, live telemetry, accounts, tracking, and server-side replay processing are outside the current product scope.

## Data and architecture

- Framework-free TypeScript under `src/core/` owns replay parsing, state reconstruction, patch lookup, combat calculations and analytics. React and browser APIs stay in the UI.
- Replay processing parses BattleRecord XML into source records, then reduces deployment actions and checkpoints into `MatchSnapshot v1`. Unknown catalog IDs and missing coordinates stay representable. One-versus-one is the verified reconstruction mode.
- Versioned catalogs record units, techs, equipment, specialists, devices and other action IDs. Balance data uses the stated game build. Analysis roles are project heuristics. Where an effect or field is unsupported, the UI discloses the gap or preserves the source record for inspection.
- The board uses SVG with keyboard round navigation and unit selection. Keep the original unit assets and shared CSS tokens. Preserve mobile layouts and browser-only replay processing.

## Roadmap and milestones

| Phase | Milestone |
| --- | --- |
| 0. Static application | Development checks pass and the build works under the GitHub Pages base path. |
| 1. Replay core | Real 1v1 replays reconstruct deployment states. Unknown IDs and malformed files have defined behavior. |
| 2. Tactical viewer | Users can navigate a complete match on desktop and mobile, inspect units and compare round changes. |
| 3. Analysis | Round metrics and rule findings link back to the board and explain their calculations. |
| 4. Export and release | Users can open a demo and export versioned replay and analysis data. Static releases support GitHub Pages and Docker. |
| 5. Optional extensions | Local multi-replay analysis, user-configured coaching and open combat telemetry can build on versioned contracts. |

Verify each milestone before moving to the next phase. Changes can ship as smaller, independently verified slices.
