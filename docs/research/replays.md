# GitHub Research: Mechabellum Replay Parsers, Archives, Ingest, and Live Trackers

*Research date: 2026-12-15. Grounded in direct inspection of GitHub repositories, manifests, license files, and source code. All findings are for independent reimplementation only.*

## Coverage

- **Queries run:** GitHub repository searches (`mechabellum replay`, `mechabellum grbr`, `mechabellum tracker`, `mechabellum stats`, top 50 `mechabellum` by stars, top 40 `mechabellum` by recent updates) and GitHub code searches (`.grbr`, `BattleRecord mechabellum`, `UserInput mechabellum`).
- **Inspected:** 15 relevant repositories (metadata, git trees, READMEs, license files, and key source files).
- **Excluded:** `KyleDerZweite/tactibellum` (this repository), `TajVirani/mechabellum-stats` (empty git repository, HTTP 409), `abix-/modforge` (unrelated multi-game mod framework with only brief Mechabellum research notes), and pure static unit-counter/cheatsheet apps with no replay, archive, ingest, or live-tracking functionality.

---

## Ranked Projects

### 1. `jtk18/mechabellum-rs` — Best Overall Reference (Parser + Ingest + Watcher + Log Ratings)
- **URL:** <https://github.com/jtk18/mechabellum-rs>
- **Stack / Activity:** Rust (workspace + Tauri 2 desktop app), pushed `2026-11-16`, 1 star.
- **License:** `MIT` (verified via root `LICENSE` and GitHub API).
- **What it does:**
  - `crates/mechabellum`: Parses `.grbr` and extracted `.xml` (`BattleRecord`) from game build 1425 onward, including 2.0 board geometry (build 2259+) and `roundFightResult` (build 2340+). Reconstructs the final round by replaying deployment actions (`final_round.rs`) because `PlayerRecord` stores the pre-deployment army of round *n* (so fight *n* is normally read from round *n+1*). Extracts ID→name mappings from `Mechabellum_Data/resources.assets` (`gen-names`).
  - `crates/server`: Axum + SQLite (`rusqlite`) ingest server (`POST /api/replays`, `/api/stats`, `/api/stats/games`, `/api/cards`) storing gzipped XML blobs so derived tables can be rebuilt, with upload validation (`validate.rs`) and player pseudonymization (`pseudonym.rs`).
  - `apps/desktop`: Tauri background watcher (`watcher.rs`) for `ProjectDatas/Replay` plus `gamelog.rs` tailing Unity's `Player.log` (Windows, macOS, Linux, and Proton `compatdata/669330`) to capture `eloScore`, `rankPoint`, and player level—fields absent from `.grbr` files.
- **Limitations:** Server/desktop stack is tightly coupled to native SQLite and Tauri; `crates/tester` is Windows-only and `crates/grounds` is Windows/macOS UI automation. Not structured as a `wasm32` browser library.

### 2. `qbisi/mechcore` + `qbisi/mechcore-replay` — Best Corpus Pipeline & Native Adapter
- **URLs:** <https://github.com/qbisi/mechcore> | <https://github.com/qbisi/mechcore-replay>
- **Stack / Activity:** Rust (`mechcore`, 4 stars, pushed `2026-12-14`) + YAML archive (`mechcore-replay`, 1 star, pushed `2026-12-14`).
- **License:**
  - `mechcore`: `MIT OR Apache-2.0` (verified in workspace `Cargo.toml`; GitHub API reports `NONE` because there is no root `LICENSE` file).
  - `mechcore-replay`: `Unknown` (no `LICENSE` file or license declaration in `README.md`).
- **What it does:**
  - `mechcore`: Deterministic simulator, canonical match/layout document model (`crates/document`), and `crates/adapter` (in-process Rust `cdylib` exposing a local socket to read live game state or submit native actions). Converts native `.grbr` files to canonical match YAML (`mechcore convert --to match`).
  - `mechcore-replay`: Append-only archive of converted match YAML documents partitioned by `matches/<version>/<BattleID>-rN.yaml` (spectator captures) and `tournaments/<date>-<region>/<BattleID>.yaml` (server-downloaded tournament matches). Preserves Elo labels and final results separately from native `.grbr`.
- **Limitations:** `mechcore-adapter` is macOS-focused (`libmechcore_adapter.dylib`) and relies on in-process injection/IL2CPP hooks pinned to a specific `GAME_VERSION`. `mechcore-replay` migrated away from storing raw `.grbr` in the current tree (raw files remain only in Git history) and has no explicit license.

### 3. `FogMoe/Mechabellum` + `FogMoe/Mechabellum-Replays` — Replay + Live Memory Collector & Community Corpus
- **URLs:** <https://github.com/FogMoe/Mechabellum> | <https://github.com/FogMoe/Mechabellum-Replays>
- **Stack / Activity:** Python, 2 stars each, pushed `2026-07-11` / `2026-07-10`.
- **License:**
  - `FogMoe/Mechabellum`: `PolyForm Noncommercial 1.0.0` (verified via `LICENSE.md`; non-commercial only).
  - `FogMoe/Mechabellum-Replays`: `Unknown` (no standard SPDX license; `README.md` / `DATA_POLICY.md` restrict use to non-commercial research/training).
- **What it does:**
  - `FogMoe/Mechabellum`: Unifies `.grbr` replay extraction (`collector/replay/extractor.py`, `parser.py`) and live Windows IL2CPP process memory reading (`collector/memory/il2cpp_reader.py`, `windows_process.py`) behind a versioned `MatchSnapshot v1` JSON Schema contract, feeding JSONL dataset export and win-probability ML pipelines.
  - `FogMoe/Mechabellum-Replays`: Community replay intake via GitHub Issue ZIP uploads (≤25 MB) with automated validation, deduplication, and per-version archiving to GitHub Releases.
- **Limitations:** Non-commercial license prevents commercial reuse. Live collector is Windows-only and depends on fragile IL2CPP memory layouts that break across game patches.

### 4. `gue88who/MechaCommunityMod` — Live In-Game Stats Overlay & Post-Game Reports
- **URL:** <https://github.com/gue88who/MechaCommunityMod>
- **Stack / Activity:** C# (mod + Windows launcher), 0 stars, pushed `2026-10-26`.
- **License:** `MIT` (verified via root `LICENSE`; GitHub API reports `NOASSERTION` due to minor formatting).
- **What it does:** In-game mod providing a live battle stats overlay, per-unit/squad inspection stats, and automatic post-game match reports saved to `Mechabellum/ProjectDatas/Stats`.
- **Limitations:** Windows x64 only; pinned to specific Steam builds (e.g., `2.0.0.5.2340` / Steam build `26153644`). Requires running a modded game client rather than external file/log observation.

### 5. `Chrisbattarbee/mechabellum-tracker` — Go Log/Replay Watcher & Live Overlay
- **URL:** <https://github.com/Chrisbattarbee/mechabellum-tracker>
- **Stack / Activity:** Go, 0 stars, pushed `2026-04-20`.
- **License:** `Unknown` (no `LICENSE` file in repository).
- **What it does:** Uses `fsnotify` (`watch.go`) to watch Unity log roots and replay folders, backfills and parses `.grbr` files by slicing out `<?xml version="1.0"`…`</BattleRecord>` (`replays.go`), persists to SQLite (`db.go`), and serves a local HTML live overlay (`live_overlay.go`, `overlay.html`).
- **Limitations:** Minimal XML parsing (primarily battle ID and `PlayerRecord` names/IDs); no license; no documented multi-build compatibility.

### 6. `ShotgunCrocodile/mechabellum_replay_parser` & `ShotgunCrocodile/mech-stats` — Early Python CLI & Web Viewer
- **URLs:** <https://github.com/ShotgunCrocodile/mechabellum_replay_parser> | <https://github.com/ShotgunCrocodile/mech-stats>
- **Stack / Activity:** Python (8 stars, pushed `2025-05-08`) / TypeScript+Vue (0 stars, pushed `2024-03-28`).
- **License:** `MIT` (`mechabellum_replay_parser`, verified via `LICENSE`); `Unknown` (`mech-stats`, no `LICENSE` file).
- **What it does:** `mechabellum_replay_parser` is a `uv`-packaged CLI (`battle` and `tech` subcommands) printing round-by-round action tables from `.grbr`. `mech-stats` is an older Vue web app with versioned static JSON game tables (`0.7.24`–`0.7.28`), a replay viewer (`Replay.vue`), and a replay fixer (`FixReplay.vue`).
- **Limitations:** Stale relative to Mechabellum 2.0+ builds; static hand-maintained `unit_data.json` / `0.7.x` tables; no ingest or live tracking.

### 7. `kimvais/mechaparabellum` — Python Replay & Log Analysis Notebooks
- **URL:** <https://github.com/kimvais/mechaparabellum>
- **Stack / Activity:** Python, 1 star, pushed `2025-08-02`.
- **License:** `BSD-3-Clause` (verified via `LICENSE`).
- **What it does:** Small Python package (`replay.py`, `actions.py`, `match_data.py`, `units.py`) and Jupyter notebooks (`replay.ipynb`, `log_analyzer.ipynb`) for exploratory `.grbr` and log analysis.
- **Limitations:** Exploratory/notebook-oriented; unmaintained since mid-2025; pre-2.0 ID tables.

### 8. `IcyIcyD/MechabellumReplayParser` — Early Action-Model Parser
- **URL:** <https://github.com/IcyIcyD/MechabellumReplayParser>
- **Stack / Activity:** Python, 1 star, pushed `2025-01-15`.
- **License:** `Unknown` (no `LICENSE` file).
- **What it does:** Maps `.grbr` XML action records into typed Python models (`buy_unit`, `level_unit`, `choose_reinforcement`, `active_tower_skill`, etc.) with hand-curated gameplay ID constants.
- **Limitations:** Unmaintained since early 2025; no license; breaks on newer unit/tech/specialist IDs and 2.0 schema changes.

### 9. `charlieprice77/MechaTracker` — Prototype Parser, OCR Docs & Sample `.grbr`s
- **URL:** <https://github.com/charlieprice77/MechaTracker>
- **Stack / Activity:** Python, 0 stars, pushed `2026-05-29`.
- **License:** `Unknown` (no `LICENSE` file).
- **What it does:** Early Python `.grbr` parser (`mechatracker/parser.py`), design docs for an OCR/overlay pipeline (`docs/mechabellum-overlay-architecture.md`), and 13 committed `.grbr` samples spanning builds 1927–2036.
- **Limitations:** Prototype stage; no license; committed `.grbr` files contain real player names.

### 10. `BigPhysh/mechabellum-replays` — Minimal Python Parser & Visualizer
- **URL:** <https://github.com/BigPhysh/mechabellum-replays>
- **Stack / Activity:** Python, 0 stars, pushed `2025-05-18`.
- **License:** `MIT` (verified via `LICENSE`).
- **What it does:** Single-file `.grbr` parser (`parser.py`) and basic visualizer (`visualizer.py`).
- **Limitations:** Minimal scope and unmaintained since May 2025.

---

## Key Takeaways for Independent Reimplementation

1. **`.grbr` structure & final-round reconstruction:** `.grbr` files wrap an XML `BattleRecord`. Because each round's `PlayerRecord` captures the army *before* that round's deployment, the post-deployment army for round *n* is normally read from round *n+1*, while the final round must be reconstructed by replaying its deployment actions (as done in `jtk18/mechabellum-rs`).
2. **Ratings require `Player.log` tailing:** Native `.grbr` files omit MMR/Elo and rank points. Tailing Unity's `Player.log` (including Proton `compatdata/669330` paths on Linux) is the clean, non-invasive way to attach `eloScore` and `rankPoint` to a `BattleID` without memory reading or game injection.
3. **ID→name tables should be asset-derived:** Hand-maintained ID tables rot every patch (`ShotgunCrocodile`, `IcyIcyD`, `kimvais`). Extracting localization tables from `Mechabellum_Data/resources.assets` with typed unknown-ID fallbacks is the durable pattern.
4. **Live tracking.** Tactibellum already reads purchases, rollbacks and fight reports from the log. Some third-party projects observe additional fields through build-specific adapters. Keep local ingestion read-only and measure which positions remain unknown.
5. **Archive & ingest hygiene:** Store raw compressed XML blobs alongside derived tables for schema rebuilds, deduplicate by `BattleID`/hash, and pseudonymize or strip player identifiers before any public sharing.
