# Mechabellum Simulation, ML, Bot & Counter Engine Research

Survey of public GitHub repositories for Mechabellum combat simulation, bots/RL, ML winrate prediction, and counter/recommendation engines (excluding `qbisi/mechcore`, already documented in [docs/internals/03_mechcore.md](../internals/03_mechcore.md)). All entries are verified against repository source trees and license files as of December 2026.

Use these projects to design independent Rust implementations and benchmarks. Check the source revision and data provenance before comparing results.

---

## Ranked Summary

| Rank | Repository | Category | Language | Verified License | Last Push | Actionable Value for Tactibellum |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | [LC1332/mechabellum-simulator](https://github.com/LC1332/mechabellum-simulator) | Combat Sim + RL Env | Python / NumPy | MIT | 2026-08-29 | **Highest.** 2D combat engine + 8 oracle benchmark suites (76.3% match over 2,349 battles) + full `pysim/rl/` stack (obs, action masks, transformer policy/value). |
| 2 | [LC1332/mechabellum-winrate-estimation](https://github.com/LC1332/mechabellum-winrate-estimation) | ML Winrate + Recommender | Python / React | MIT | 2026-08-14 | **High.** Bilinear logistic + Transformer winrate models (`logistic_v1`, `logistic_battle_skill_v2`, `transformer_v2_damage_terminal`) and fast counterfactual unit recommender. |
| 3 | [FogMoe/Mechabellum](https://github.com/FogMoe/Mechabellum) | ML Pipeline + Live/Replay Collector | Python | PolyForm Noncommercial 1.0.0 | 2026-07-11 | **High (architecture only).** Versioned `match-snapshot/v1` schema unifying replay and live memory snapshots, plus `datasets/features/models/training/inference` layout. The repository declares noncommercial terms. |
| 4 | [JoaoDanielRamos/guidebellum](https://github.com/JoaoDanielRamos/guidebellum) | Unit Calculator + Board Planner | TypeScript | MIT | 2026-12-14 | **Medium-High.** Game-file-backed unit/tech/item/specialist stat & cost calculator ("Unit Lab") and board planner. |
| 5 | [LukeSideris/mechabellum](https://github.com/LukeSideris/mechabellum) | Combat / TTK Calculator | TypeScript | MIT | 2025-05-06 | **Medium.** Clean analytical Time-to-Kill (TTK) math (`src/algorithms/timeToKill.ts`) with tech/mod modifiers. |
| 6 | [JacobSanford/mechabellum-field-guide](https://github.com/JacobSanford/mechabellum-field-guide) | Sourced Counter Dataset | Python / YAML | MIT (code) / CC BY 4.0 (data) | 2026-12-05 | **Medium.** Patch-aware YAML matchup schema with explicit conditions, evidence strength, and CI validation. |
| 7 | [alex-3015/mechabellum-konter](https://github.com/alex-3015/mechabellum-konter) | Counter Matrix + Tech Toggles | HTML / JS | MIT | 2026-12-08 | **Medium.** Current-patch (2.1.0.3, 34 units) counter matrix modeling tech-induced matchup flips. |
| 8 | [mpeschina/MechabellumCounters](https://github.com/mpeschina/MechabellumCounters) | Composition Counter Ranker | Python | GPL-3.0 | 2026-10-13 | **Low-Medium.** Weighted enemy-army scoring into S–D/E tiers (28 units + selected techs). |
| 9 | [mathiasKorte/ebm](https://github.com/mathiasKorte/ebm) | C++ Combat Sim Prototype | C++20 | GPL-3.0 | 2025-01-22 | **Low.** Basic entity/board/weapon C++ skeleton; planned Monte Carlo, CUDA, and RL are unimplemented. |
| 10 | [Egecan33/mechabellum-build-assistant](https://github.com/Egecan33/mechabellum-build-assistant) | Counter & Vulnerability Tool | Python | Unknown (no license) | 2026-10-16 | **Low.** Simple deterministic `rank_counters()` / `find_vuln()` over scraped Mechamonarch data. |

---

## Detailed Breakdown by Category

### 1. Combat Simulation & RL Environments

#### [LC1332/mechabellum-simulator](https://github.com/LC1332/mechabellum-simulator) — MIT
- **What it is:** Pure Python + NumPy 2D combat simulator (`pysim/engine.py`, `pysim/battlefield/`, `pysim/deploy.py`, `pysim/skills.py`, `pysim/transition/`), `.grbr` replay importer (`tools/replay2json.py`), FastAPI sandbox/benchmark player, and an RL stack (`pysim/rl/`).
- **Why it matters:**
  - **Oracle calibration methodology:** Evaluates against 8 benchmark suites (`s24`–`s29c`: unit pairs, replay anchors, official comps, tech variants, chaff/crawler pushing, repair calibration) achieving **1,793 / 2,349 (≈76.3%)** win/loss agreement with the live game.
  - **RL architecture:** `pysim/rl/` defines observation encoding (`observation.py`, `features.py`), legal action masks (`masks.py`), multi-round prefix environments (`prefix_env.py`), evaluation arena (`arena.py`), and Transformer policy/value configs (`configs/rl/transformer_*.json`).
- **Limitations:** Pure Python/NumPy limits rollout throughput compared to Rust; ~23.7% oracle divergence remains on complex physics/tech interactions; docs and comments are mostly in Chinese.

#### [mathiasKorte/ebm](https://github.com/mathiasKorte/ebm) — GPL-3.0
- **What it is:** C++20/CMake prototype (*Explorator Belli Mechani*) with `board`, `mech`, `unit`, `weapon`, `item`, and `gui` modules.
- **Limitations:** Stale (last push Jan 2025). Core game reproduction is incomplete, and the README explicitly marks Monte-Carlo move search, GPU/CUDA parallelism, and RL as unimplemented.

#### Other Simulation / Bot Prototypes (Low Priority)
- [0xAell/Mechabellum-prototype](https://github.com/0xAell/Mechabellum-prototype) (TypeScript, **Unknown / no license**, pushed 2026-12-14): Headless formation/combat simulator (`simulateMatch.ts`, `simulateAiVsAi.ts`, `autoPrep.ts`), but built for a separate Mechabellum-inspired game (*Ashen Hallow*), not Mechabellum's units or rules.
- [EricDBallam/MechaLearner](https://github.com/EricDBallam/MechaLearner) (Python/Pygame, **Unknown / no license**, pushed 2025-10-28): 7-file Pygame board/unit prototype; no RL agent or training loop exists yet.
- [dsp6855/Mechabellum-turn-based-combat-system](https://github.com/dsp6855/Mechabellum-turn-based-combat-system) (Single HTML, **Unknown / no license**, pushed 2025-09-26): Minimal browser turn-based combat toy.

---

### 2. ML Winrate Prediction, Analytics & Vision

#### [LC1332/mechabellum-winrate-estimation](https://github.com/LC1332/mechabellum-winrate-estimation) — MIT
- **What it is:** End-to-end ML winrate estimator and unit recommender with FastAPI backend (`backend/app/inference.py`) and React frontend.
- **Models & approach:**
  - **Bilinear Logistic baseline (`logistic_v1`, `logistic_battle_skill_v2`, `logistic_strategy`):** Models round win probability as $\sigma(\sum_{i,j} w_{ij} a_i b_j + \sum_i u_i a_i + \sum_j v_j b_j)$ where $a_i, b_j$ are resource-investment shares per unit. Yields interpretable pairwise counter weights $w_{ij}$ and enables instant counterfactual unit recommendation (fix opponent vector $b$, rank marginal gain of adding unit $i$).
  - **Transformer models (`transformer_v1`, `transformer_v2_damage_terminal`):** Sequence/token-based models incorporating spatial/round context and terminal HP damage.
- **Limitations:** Early logistic baseline trained on ~1,000–3,000 games across multiple patches (~55%+ accuracy) without full economy/positioning fidelity; sensitive to balance patches.

#### [FogMoe/Mechabellum](https://github.com/FogMoe/Mechabellum) — PolyForm Noncommercial 1.0.0
- **What it is:** Python replay (`.grbr`) + live Windows IL2CPP memory collector (`src/mechabellum/collector/`) feeding a structured ML pipeline (`datasets/`, `features/`, `models/`, `training/`, `inference/`). Paired with [FogMoe/Mechabellum-Replays](https://github.com/FogMoe/Mechabellum-Replays) (**Unknown / no license**).
- **Architectural takeaways:**
  - **Unified contract:** `contracts/match-snapshot/v1/schema.json` enforces identical feature schemas between offline replay extraction and live match state.
  - **Planned roadmap (`TODO.md`):** Highlights key modeling pitfalls—representing squads as tokens with center-line-normalized coordinates, explicit unknown-ID masks (never silently zeroing new-patch IDs), and multi-task targets (final win + net round HP damage).
- **Limitations:** **PolyForm Noncommercial 1.0.0** is not OSI-approved and forbids commercial use; live reader is Windows-only IL2CPP memory scraping; many P1B/P2 ML items in `TODO.md` remain unchecked.

#### Computer Vision Prototypes (Not Recommended for Core Engine)
- [niinja2/mechabellum-vision](https://github.com/niinja2/mechabellum-vision) (**Unknown / no license**, pushed 2026-11-28): Screen-recording unit detection/tracking experiments; repository contains mostly demo videos/images without a reusable code library.
- [Tiniqua/MechabellumUnitAnalyserTensorNN](https://github.com/Tiniqua/MechabellumUnitAnalyserTensorNN) (Python, **Unknown / no license**, pushed 2025-03-19): Single-script (`trainingNN.py`) WIP neural-net screenshot classifier.

---

### 3. Counter, Strategy & Breakpoint Engines

- **[JoaoDanielRamos/guidebellum](https://github.com/JoaoDanielRamos/guidebellum)** (TypeScript, **MIT**, pushed 2026-12-14): Extracts unit, tech, item, reinforcement card, and specialist data from game files; provides a stat/cost calculator ("Unit Lab") and deployment Board Planner. No combat simulation or automated counter solver.
- **[LukeSideris/mechabellum](https://github.com/LukeSideris/mechabellum)** (TypeScript, **MIT**, pushed 2025-05-06): Analytical Time-to-Kill (TTK) calculator (`src/algorithms/timeToKill.ts`) accounting for unit stats and tech modifiers. Useful reference for deterministic breakpoint math; outdated unit roster (May 2025).
- **[JacobSanford/mechabellum-field-guide](https://github.com/JacobSanford/mechabellum-field-guide)** (Python/YAML, **MIT code / CC BY 4.0 data**, pushed 2026-12-05): Sourced, patch-tagged matchup YAML dataset (`data/matchups/*.yaml`, `data/intents.yaml`) recording counter conditions and evidence strength. Static cheat-sheet generator, not a live board solver.
- **[alex-3015/mechabellum-konter](https://github.com/alex-3015/mechabellum-konter)** (HTML/JS, **MIT**, pushed 2026-12-08): Patch 2.1.0.3 (34 units) counter matrix with tech-toggle overrides showing when a tech flips a matchup. Pure lookup table; no composition aggregation.
- **[mpeschina/MechabellumCounters](https://github.com/mpeschina/MechabellumCounters)** (Python, **GPL-3.0**, pushed 2026-10-13): Weighted enemy-composition counter scorer outputting S–D/E tiers across 28 units + selected tech variants. Static weights; ignores positioning, economy, and levels.
- **[Egecan33/mechabellum-build-assistant](https://github.com/Egecan33/mechabellum-build-assistant)** (Python, **Unknown / no license**, pushed 2026-10-16): Deterministic `rank_counters()` and `find_vuln()` tallying scraped Mechamonarch counters.
- **[Tiniqua/MechabellumUnitRecommender](https://github.com/Tiniqua/MechabellumUnitRecommender)** (Python, **Unknown / no license**, pushed 2025-03-19): Single-file (`mechabellum.py`) cost + counter effectiveness heuristic.
- **[pyguy12/mechabellum-composition-calculator](https://github.com/pyguy12/mechabellum-composition-calculator)** (TypeScript, **Unknown / no license**, pushed 2025-06-29): Static counter-lookup React/Redux app.
- **[dsp6855/Clearly-s-Mechabellum-Voice-Unit-Counter-Tool](https://github.com/dsp6855/Clearly-s-Mechabellum-Voice-Unit-Counter-Tool)** (HTML, **Unknown / no license**, pushed 2025-09-23): Voice-input wrapper over a static counter table.
- **[thricedev/mechabellum-breakpoint-matrix](https://github.com/thricedev/mechabellum-breakpoint-matrix)** (**AGPL-3.0**, pushed 2023-07-08): Stale 2023 damage/breakpoint calculator.

---

## Actionable Recommendations for Tactibellum

1. **Fastest path to a working recommender (Phase: Analytics / Coaching):**
   - Implement an independent **bilinear investment-share winrate model** (inspired by `LC1332/mechabellum-winrate-estimation`) in `crates/core/` trained offline on Tactibellum's parsed `.grbr` replay corpus, with pure-Rust inference that compiles to `wasm32-unknown-unknown`.
   - Combine it with **analytical TTK / breakpoint math** (inspired by `LukeSideris/mechabellum`) and **tech-conditional counter rules** (inspired by `JacobSanford/mechabellum-field-guide` and `alex-3015/mechabellum-konter`) so recommendations remain explainable and accurate immediately after balance patches.
2. **Unified snapshot contract:**
   - Adopt a versioned, framework-free round-state schema (like `FogMoe/Mechabellum`'s `match-snapshot/v1` concept) shared between replay reconstruction and live match state, preserving unknown IDs explicitly rather than zeroing them.
3. **Simulation & RL calibration:**
   - Follow `LC1332/mechabellum-simulator`'s **oracle benchmark suite** pattern (unit pairs, replay anchors, tech probes, chaff/crawler dynamics) to measure any Rust simulator's win/loss fidelity against real replays before building search or RL policies on top.
