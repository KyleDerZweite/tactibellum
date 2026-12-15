# GitHub Survey: Mechabellum Data, Catalogs, Planners, Dashboards, Overlays & Companion Apps

Survey of public GitHub repositories (inspected December 2026) covering game data catalogs, wikis, board planners, analytics dashboards, overlays, and counter/companion apps. Standalone replay parsers and combat simulator engines are excluded.

Projects are ranked by data completeness/provenance, maintenance recency, source quality, and license clarity.

## Ranked Summary

| Rank | Repository | Category | Stack | Last Push | Verified License |
| --- | --- | --- | --- | --- | --- |
| 1 | [JoaoDanielRamos/guidebellum](https://github.com/JoaoDanielRamos/guidebellum) | Catalog, Unit Lab, Board Planner, Wiki | Next.js / TypeScript | 2026-12-14 | `MIT` |
| 2 | [gue88who/MechaCommunityMod](https://github.com/gue88who/MechaCommunityMod) | In-Game Overlay & Match Report Mod | C# (BepInEx) | 2026-10-26 | `MIT` (in `LICENSE`) |
| 3 | [JacobSanford/mechabellum-field-guide](https://github.com/JacobSanford/mechabellum-field-guide) | Patch-Aware Dataset & Cheat Sheets | Python / YAML | 2026-12-05 | `MIT` (code), `CC-BY-4.0` (data) |
| 4 | [alex-3015/mechabellum-konter](https://github.com/alex-3015/mechabellum-konter) | Counter Sheet & Tech-Toggle App | HTML / JS / JSON | 2026-12-08 | `MIT` |
| 5 | [LukeSideris/mechabellum](https://github.com/LukeSideris/mechabellum) | Unit Analysis & Combat Calculator | React / TypeScript / Vite | 2025-05-06 | `MIT` |
| 6 | [GTX950L/mechabellum-encyclopedia](https://github.com/GTX950L/mechabellum-encyclopedia) | Encyclopedia / Wiki (zh-CN) | MkDocs Material / Python | 2026-09-24 | `MIT` |
| 7 | [FogMoe/Mechabellum](https://github.com/FogMoe/Mechabellum) | Live-Match Analytics & Win-Prob Toolkit | Python | 2026-07-11 | `PolyForm-Noncommercial-1.0.0` |
| 8 | [mpeschina/MechabellumCounters](https://github.com/mpeschina/MechabellumCounters) | Unit Counter Companion App | Python (Streamlit) | 2026-10-13 | `GPL-3.0` |
| 9 | [LuckLuffy/MechabellumData](https://github.com/LuckLuffy/MechabellumData) | Patch Monitor & Unit Data Table | Python / Web | 2026-12-07 | Unknown (no license file) |
| 10 | [mechstats/mech-data](https://github.com/mechstats/mech-data) | Extracted Game Data Snapshots | JSON / Gradle | 2025-10-23 | Unknown (no license file) |
| 11 | [s-just/mechabellum-builder](https://github.com/s-just/mechabellum-builder) | Grid Board Planner | Next.js / Tailwind | 2023-08-07 | `MIT` |
| 12 | [Egecan33/mechabellum-build-assistant](https://github.com/Egecan33/mechabellum-build-assistant) | Army Vulnerability & Counter Assistant | Python (Streamlit) | 2026-10-16 | Unknown (no license file) |
| 13 | [pyguy12/mechabellum-composition-calculator](https://github.com/pyguy12/mechabellum-composition-calculator) | Composition Counter Calculator | React / TS + Scraper | 2025-06-29 | Unknown (no license file) |
| 14 | [charlieprice77/MechaTracker](https://github.com/charlieprice77/MechaTracker) | Game & Stat Tracker | Python | 2026-05-29 | Unknown (no license file) |
| 15 | [llxlzx/MechabellumFriendOverlay](https://github.com/llxlzx/MechabellumFriendOverlay) | In-Game Friend List Overlay | C# (MelonMod) | 2026-09-22 | Unknown (no license file) |
| 16 | [kimvais/mechaparabellum](https://github.com/kimvais/mechaparabellum) | Log & Replay Analysis Notebooks | Python / Jupyter | 2025-08-02 | `BSD-3-Clause` |
| 17 | [Chrisbattarbee/mechabellum-tracker](https://github.com/Chrisbattarbee/mechabellum-tracker) | Match Tracker CLI/Service | Go | 2026-04-20 | Unknown (no license file) |
| 18 | [yifeichen/mechabellum-matchup](https://github.com/yifeichen/mechabellum-matchup) | Matchup & Unit Stats Web App | Angular / TypeScript | 2026-11-01 | Unknown (no license file) |
| 19 | [dsp6855/Clearly-s-Mechabellum-Voice-Unit-Counter-Tool](https://github.com/dsp6855/Clearly-s-Mechabellum-Voice-Unit-Counter-Tool) | Voice-Driven Counter Reference | Single-file HTML | 2025-09-23 | Unknown (no license file) |
| 20 | [kisatothedream/mechabellumboardviewer](https://github.com/kisatothedream/mechabellumboardviewer) | Static Board / Replay Viewer | Single-file HTML | 2026-08-23 | Unknown (no license file) |
| 21 | [sistoimenov/mechabellum-cheatsheet](https://github.com/sistoimenov/mechabellum-cheatsheet) | Static Unit Cheat Sheet | Single-file HTML | 2025-08-15 | Unknown (no license file) |
| 22 | [thricedev/mechabellum-breakpoint-matrix](https://github.com/thricedev/mechabellum-breakpoint-matrix) | Damage Breakpoint Calculator | Docs / Config | 2023-07-08 | `AGPL-3.0` |

---

## Category Breakdown

### 1. Game Data, Catalogs & Wikis

- **[JoaoDanielRamos/guidebellum](https://github.com/JoaoDanielRamos/guidebellum)** (`MIT`) — Most complete open-source reference on GitHub. `data/` holds structured JSON (`units.json`, `items.json`, `upgrades.json`, `levels.json`, `openings.json`, `matchups.json`, `tech-matchups.json`, `tags.json`, `patch.json`, `boards.json`, `board-codes.json`) covering 33 units, 241 techs, 26 items, 131 reinforcement cards, 16 specialists, and 29 starting lineups extracted from game files, plus a Unit Lab stat/cost calculator, Board Planner, and Drizzle-backed community strategies.
  - *Limitations:* Web-app-oriented schema (Next.js + Postgres/Drizzle for strategies); game-file extraction pipeline itself is not in `scripts/` (only `pictures.mjs`), so updates depend on manual/external extraction.
- **[JacobSanford/mechabellum-field-guide](https://github.com/JacobSanford/mechabellum-field-guide)** (`MIT` code / `CC-BY-4.0` data in `LICENSE-DATA.md`) — Schema-validated YAML dataset (`data/units/`, `data/techs/`, `data/matchups/`, `data/patches/`, `data/synergies.yaml`, `data/sources.yaml`) with Python generators and tests for patch-aware beginner cheat sheets.
  - *Limitations:* Curated/sourced matchup prose rather than raw numeric game-file dumps; beginner-focused scope.
- **[GTX950L/mechabellum-encyclopedia](https://github.com/GTX950L/mechabellum-encyclopedia)** (`MIT`) — Text-only MkDocs Material encyclopedia in Simplified Chinese covering units, techs, economy, and match mechanics (`content/`, `scripts/`).
  - *Limitations:* Chinese-only; prose documentation rather than machine-readable stat tables.
- **[LuckLuffy/MechabellumData](https://github.com/LuckLuffy/MechabellumData)** (`Unknown`) — Automated pipeline (`steam_fetcher.py`, `balance_monitor.py`, `change_parser.py`, `sheet_updater.py`, `convert_to_json.py`, `server.py`) that monitors Steam balance announcements, parses patch notes via DeepSeek, updates an Excel workbook (`钢铁指挥官兵种数据9.25.xlsx`), and serves a web frontend.
  - *Limitations:* No license; relies on LLM parsing of Steam patch notes (error-prone vs. direct game-asset extraction); Chinese UI/data.
- **[mechstats/mech-data](https://github.com/mechstats/mech-data)** (`Unknown`) — Versioned game-data snapshots (`data/1.8.0.1/`, `1.8.0.2/`, `1.8.0.3/`, `latest/`) intended for mapping numeric replay IDs.
  - *Limitations:* No license; stale at patch `1.8.0.3` (last pushed Oct 2025); author notes extraction may contain mistakes.

### 2. Overlays & In-Game Companion Mods

- **[gue88who/MechaCommunityMod](https://github.com/gue88who/MechaCommunityMod)** (`MIT` in `LICENSE`, though GitHub API reports `NOASSERTION`) — Full C# BepInEx mod + Windows launcher/installer (`Plugins/`, `Launcher/`, `LauncherCore/`, `Shared/`, `compatibility.json`). Provides live battle stats overlay (`F8`), selected-unit stats, post-game match reports saved to `Mechabellum/ProjectDatas/Stats`, and opt-in beacon/sentry-missile range previews.
  - *Limitations:* Windows x64 only; tightly coupled to specific Unity/Steam builds (e.g. `2.0.0.5.2340` / Steam build `26153644`); requires game injection via BepInEx.
- **[llxlzx/MechabellumFriendOverlay](https://github.com/llxlzx/MechabellumFriendOverlay)** (`Unknown`) — C# MelonLoader mod adding an in-game friend list overlay.
  - *Limitations:* No license; Windows/MelonLoader dependency; narrow social/UI scope.

### 3. Analytics Dashboards & Match Trackers

- **[FogMoe/Mechabellum](https://github.com/FogMoe/Mechabellum)** (`PolyForm-Noncommercial-1.0.0` in `LICENSE.md`) — Python analytics toolkit with `contracts/`, `src/`, `tests/` for replay + live-match data collection, ML model training, and win-probability prediction.
  - *Limitations:* Non-commercial license restricts commercial reuse; Python-only workflow.
- **[charlieprice77/MechaTracker](https://github.com/charlieprice77/MechaTracker)** (`Unknown`) — Python (`uv`) desktop/local stat tracker (`mechatracker/`, `data/`, `replay_files/`).
  - *Limitations:* No license; minimal documentation; early-stage.
- **[Chrisbattarbee/mechabellum-tracker](https://github.com/Chrisbattarbee/mechabellum-tracker)** (`Unknown`) — Lightweight Go tracker (`cmd/`, `internal/tracker/`).
  - *Limitations:* No license; no README; minimal source.
- **[kimvais/mechaparabellum](https://github.com/kimvais/mechaparabellum)** (`BSD-3-Clause`) — Small Python package + Jupyter notebooks (`log_analyzer.ipynb`, `replay.ipynb`) for ad-hoc log/replay analysis.
  - *Limitations:* Exploratory notebooks rather than a maintained dashboard.

### 4. Board Planners & Formation Tools

- **[JoaoDanielRamos/guidebellum](https://github.com/JoaoDanielRamos/guidebellum)** (`MIT`) — Includes an interactive deployment-grid Board Planner with shareable board codes (`data/board-codes.json`, `data/boards.json`).
- **[s-just/mechabellum-builder](https://github.com/s-just/mechabellum-builder)** (`MIT`) — Next.js + Tailwind grid placement planner with JSON save/load.
  - *Limitations:* Unmaintained since Aug 2023; missing all post-2023 units and board changes.
- **[kisatothedream/mechabellumboardviewer](https://github.com/kisatothedream/mechabellumboardviewer)** (`Unknown`) — Single-file HTML board/replay viewer (`mechabellum-replay-viewer.html`).
  - *Limitations:* No license; monolithic HTML file.
- **[x1pee/MechaAdvisor](https://github.com/x1pee/MechaAdvisor)** (`Unknown`) — Overview repo only; actual planner prototype is distributed as closed-source downloads on `pmxp.fun` (excluded from source ranking).

### 5. Counter Assistants, Calculators & Cheat Sheets

- **[alex-3015/mechabellum-konter](https://github.com/alex-3015/mechabellum-konter)** (`MIT`) — Actively maintained static web app with structured JSON (`data/units.json`, `techrefs.json`, `gametexts.json`, `icons.json`), `i18n/`, tests, and tech-toggle counter logic.
  - *Limitations:* Primarily German-first (`README.en.md` available); static heuristic counter tables rather than simulation-backed.
- **[LukeSideris/mechabellum](https://github.com/LukeSideris/mechabellum)** (`MIT`) — Clean React/TS Vite app with `src/combatCalculator/`, `src/algorithms/`, `src/unitDisplay/`, and `src/data/`.
  - *Limitations:* Last updated May 2025; unit stats lag behind 2026 patches.
- **[mpeschina/MechabellumCounters](https://github.com/mpeschina/MechabellumCounters)** (`GPL-3.0`) — Streamlit counter-matrix app (`unit_data.py`, `new_matrix.py`, `streamlit_app.py`).
  - *Limitations:* Copyleft (`GPL-3.0`); hardcoded Python counter matrices.
- **[Egecan33/mechabellum-build-assistant](https://github.com/Egecan33/mechabellum-build-assistant)** (`Unknown`) — Streamlit companion (`mechabellum_builder.py`) with wiki scraper (`scp_wki.py`) for counters, army vulnerabilities, and tier-based suggestions.
  - *Limitations:* No license; depends on fragile wiki scraping.
- **[pyguy12/mechabellum-composition-calculator](https://github.com/pyguy12/mechabellum-composition-calculator)** (`Unknown`) — React/TS composition counter calculator (`frontend/`) with a `scraper/`.
  - *Limitations:* No license; last updated Jun 2025.
- **[yifeichen/mechabellum-matchup](https://github.com/yifeichen/mechabellum-matchup)** (`Unknown`) — Angular/TS matchup app backed by `Unit Stats.csv`.
  - *Limitations:* No license; flat CSV stat table.
- **[dsp6855/Clearly-s-Mechabellum-Voice-Unit-Counter-Tool](https://github.com/dsp6855/Clearly-s-Mechabellum-Voice-Unit-Counter-Tool)** (`Unknown`) and **[sistoimenov/mechabellum-cheatsheet](https://github.com/sistoimenov/mechabellum-cheatsheet)** (`Unknown`) — Single-file HTML counter/cheat-sheet tools (the former adds browser Web Speech voice input).
  - *Limitations:* No license; manually maintained inline HTML/JS.
- **[thricedev/mechabellum-breakpoint-matrix](https://github.com/thricedev/mechabellum-breakpoint-matrix)** (`AGPL-3.0`) — Early damage/breakpoint calculator.
  - *Limitations:* Abandoned (Jul 2023); `AGPL-3.0`; repo contains only `README.md` and `LICENSE`.

---

## Takeaways for Tactibellum

1. **Best permissive catalog & planner reference:** `JoaoDanielRamos/guidebellum` (`MIT`) is the strongest reference for data schema design (units, techs, items, cards, specialists, board codes) and Unit Lab / Board Planner UX.
2. **Best permissive curated matchup schema:** `JacobSanford/mechabellum-field-guide` (`MIT` code / `CC-BY-4.0` data) and `alex-3015/mechabellum-konter` (`MIT`) provide clean, testable patterns for patch-aware counter/tech-toggle data.
3. **Best in-game telemetry/overlay reference:** `gue88who/MechaCommunityMod` (`MIT`) demonstrates what live battle stats and post-game report fields players value, though its BepInEx injection model is Windows-only and build-fragile compared to local-first replay/log analysis.
4. **License caution:** Over half of Mechabellum GitHub tools have no license file (all rights reserved by default), and `FogMoe/Mechabellum` (`PolyForm-Noncommercial-1.0.0`), `mpeschina/MechabellumCounters` (`GPL-3.0`), and `thricedev/mechabellum-breakpoint-matrix` (`AGPL-3.0`) carry non-permissive terms.
