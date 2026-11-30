# Mechabellum community tools

A directory of public third-party Mechabellum tools, data, and references. Repository descriptions summarize GitHub About and README, or the project files when documentation is sparse.

Last checked on 2026-11-29. Repository status uses the latest GitHub push date. **Recent activity** means a push within the past year. **Stale** means a year or more without a push. **Archived** comes from GitHub and **Discontinued** from the author. Activity alone does not establish stability or compatibility with the current game patch.

“Not stated” means no repository license was identified. Bundled game assets and contributed data may have separate terms.

## Tactibellum provenance

- The patch catalog and unit reference use the [build 2340 configuration](https://github.com/qbisi/mechcore/tree/c6326dae74da9542e03c34da0c0b8066be193ae6/config). The stationary armor, burst and beam ramp models use the [simulator configuration and Rust implementation](https://github.com/qbisi/mechcore/tree/39599c09cd0de4b9cbd3fe92b121e98721583f6e) for the same build.
- Replay fields were cross-checked against the MIT replay parser below. Replay-only unit labels use the [MechData names](https://github.com/jtk18/mechabellum-rs/blob/cbb6445941a7ff6238486e8ccce51cf96dae2c05/crates/mechabellum/data/names.json). The fight-result logic uses the [build 2340 and legacy record definitions](https://github.com/jtk18/mechabellum-rs/blob/cbb6445941a7ff6238486e8ccce51cf96dae2c05/crates/mechabellum/src/replays/battle_record.rs). [Reference 2340](fixtures/replays/reference-2340.grbr) keeps the first two deployment rounds of the [upstream capture](https://github.com/jtk18/mechabellum-rs/blob/cbb6445941a7ff6238486e8ccce51cf96dae2c05/crates/mechabellum/fixtures/battle_record_2340.xml) with replacement player names and IDs. See its [MIT notice](fixtures/replays/LICENSE.jtk18.txt).
- Legacy ID references include [mech-data 1.8.0.3](https://github.com/mechstats/mech-data/tree/ac0f0e833ff2a4ea89fa899582982dc661dd03a8/data/1.8.0.3) and [FogMoe's unit lookup](https://github.com/FogMoe/Mechabellum/blob/4d6379abbcd0cda30146dfc3749341876e4b8d25/src/mechabellum/collector/unit_catalog.py). Death Knell's reference values use its [community wiki article](https://wiki.mbxmas.com/units/ground/death-knell/).

## Replay parsers, viewers and match statistics

| RepoName | Description | License | Status |
| --- | --- | --- | --- |
| [BigPhysh/mechabellum-replays](https://github.com/BigPhysh/mechabellum-replays) | Reconstructs unit positions from replay actions and snapshots and exports round plots or an animated GIF. | MIT | Stale (2025-05-18) |
| [charlieprice77/MechaTracker](https://github.com/charlieprice77/MechaTracker) | Project for tracking Mechabellum games and statistics. | Not stated | Recent activity (2026-05-29) |
| [Chrisbattarbee/mechabellum-tracker](https://github.com/Chrisbattarbee/mechabellum-tracker) | Go project for tracking Mechabellum matches. | Not stated | Recent activity (2026-04-20) |
| [D-Dedenbach/mechabellum-data](https://github.com/D-Dedenbach/mechabellum-data) | Scripts for reading Mechabellum log data. | Not stated | Stale (2025-08-16) |
| [IcyIcyD/MechabellumReplayParser](https://github.com/IcyIcyD/MechabellumReplayParser) | Experimental replay parser and ID mappings. The author describes development as abandoned. | Not stated | Discontinued (2025-01-15) |
| [jtk18/mechabellum-rs](https://github.com/jtk18/mechabellum-rs) | Rust replay library and CLI with ID resolution, SQLite-backed statistics, and automated testing tools. | MIT | Recent activity (2026-11-16) |
| [kimvais/mechaparabellum](https://github.com/kimvais/mechaparabellum) | Work-in-progress command-line toolkit for saved replays and Mechabellum statistics. | BSD-3-Clause | Stale (2025-08-02) |
| [kisatothedream/mechabellumboardviewer](https://github.com/kisatothedream/mechabellumboardviewer) | Single-file browser viewer for local .grbr replays with round-by-round deployments and actions. | Not stated | Recent activity (2026-08-23) |
| [Shooshte/mechabellum](https://github.com/Shooshte/mechabellum) | Next.js Mechabellum web app with replay fixtures. | Not stated | Stale (2024-01-05) |
| [ShotgunCrocodile/mechabellum_replay_parser](https://github.com/ShotgunCrocodile/mechabellum_replay_parser) | Python CLI for reading .grbr files, including round actions and technology loadouts. | MIT | Stale (2025-05-08) |
| [TajVirani/mechabellum-stats](https://github.com/TajVirani/mechabellum-stats) | Reads saved files to produce player statistics. | Not stated | Stale (2025-02-01) |

## Battle simulation and research

| RepoName | Description | License | Status |
| --- | --- | --- | --- |
| [aled1027/mechabellum](https://github.com/aled1027/mechabellum) | Vite-based Mechabellum simulator. | Not stated | Recent activity (2026-02-06) |
| [BravoNiceCatch/iron-commander-prototype](https://github.com/BravoNiceCatch/iron-commander-prototype) | Prototype exploring Mechabellum combat mechanics and unit data, with design and research notes. | Not stated | Recent activity (2026-05-24) |
| [dsp6855/Mechabellum-turn-based-combat-system](https://github.com/dsp6855/Mechabellum-turn-based-combat-system) | Single-file experiment with a turn-based Mechabellum combat system. | Not stated | Stale (2025-09-26) |
| [EricDBallam/MechaLearner](https://github.com/EricDBallam/MechaLearner) | Pygame combat prototype with manual placement and rule-based battles. Reinforcement learning is a stated goal. | Not stated | Stale (2025-10-28) |
| [FogMoe/Mechabellum](https://github.com/FogMoe/Mechabellum) | Python toolkit for replay and live-match data collection, dataset generation, training, and round-level win probability. | [PolyForm Noncommercial 1.0.0](https://github.com/FogMoe/Mechabellum/blob/main/LICENSE.md) | Recent activity (2026-07-11) |
| [LC1332/mechabellum-simulator](https://github.com/LC1332/mechabellum-simulator) | Python and NumPy battle engine with a deployment sandbox, benchmark player, and benchmark datasets. | MIT | Recent activity (2026-08-29) |
| [LC1332/mechabellum-winrate-estimation](https://github.com/LC1332/mechabellum-winrate-estimation) | Machine-learning project for estimating win probability from battle positions, with a FastAPI backend and browser demo. | MIT | Recent activity (2026-08-14) |
| [mathiasKorte/ebm](https://github.com/mathiasKorte/ebm) | Experimental Monte Carlo engine and analyzer for exploring battles and decisions. | GPL-3.0 | Stale (2025-01-22) |
| [niinja2/mechabellum-vision](https://github.com/niinja2/mechabellum-vision) | Research prototype for detecting and tracking units in screen recordings, evaluated on one map. | Not stated | Recent activity (2026-11-28) |
| [qbisi/mechcore](https://github.com/qbisi/mechcore) | Deterministic simulator, battle recorder, and player with standalone HTML export. | [MIT OR Apache-2.0 (Rust workspace)](https://github.com/qbisi/mechcore/blob/HEAD/Cargo.toml) | Recent activity (2026-11-29) |

## Tactics, placement and unit calculators

| RepoName | Description | License | Status |
| --- | --- | --- | --- |
| [alex-3015/mechabellum-konter](https://github.com/alex-3015/mechabellum-konter) | German interactive counter cheat sheet with technology switches. | MIT | Recent activity (2026-10-22) |
| [AlvaroGReg/MechabellumUtil](https://github.com/AlvaroGReg/MechabellumUtil) | In-progress browser utilities for Mechabellum. | Not stated | Stale (2023-05-27) |
| [dsp6855/Clearly-s-Mechabellum-Voice-Unit-Counter-Tool](https://github.com/dsp6855/Clearly-s-Mechabellum-Voice-Unit-Counter-Tool) | Voice-operated unit counter reference. | Not stated | Stale (2025-09-23) |
| [dsp6855/Clearlys-Mechabellum-Unit-Counter-Reference](https://github.com/dsp6855/Clearlys-Mechabellum-Unit-Counter-Reference) | Interactive reference for units and common counters. | [CC BY-NC-SA, version unspecified](https://github.com/dsp6855/Clearlys-Mechabellum-Unit-Counter-Reference/blob/HEAD/LICENSE) | Stale (2025-08-21) |
| [Egecan33/mechabellum-build-assistant](https://github.com/Egecan33/mechabellum-build-assistant) | Streamlit assistant for unit counters, composition vulnerabilities, and tier-based suggestions. | Not stated | Recent activity (2026-10-16) |
| [Emanuel6/meco-mechabellum-counter](https://github.com/Emanuel6/meco-mechabellum-counter) | Unit counter tool published as MECO. | Not stated | Stale (2024-09-24) |
| [grapeshotgooley/MechabellumCountCalculator](https://github.com/grapeshotgooley/MechabellumCountCalculator) | Unit counter calculator. | Not stated | Stale (2025-07-05) |
| [ianfdk/mechabb](https://github.com/ianfdk/mechabb) | Matchup calculator for hits to kill and the effects of upgrades or specialists. | GPL-3.0 | Stale (2025-06-01) |
| [LukeSideris/mechabellum](https://github.com/LukeSideris/mechabellum) | Source for Mecha Combat Calculator, a web tool for analyzing Mechabellum units. | MIT | Stale (2025-05-06) |
| [magJ/mechabellum_unit_data](https://github.com/magJ/mechabellum_unit_data) | Extracts unit stats from a local game installation and renders an interactive hits-to-kill and time-to-kill matrix. | Not stated | Recent activity (2026-08-06) |
| [mordeng/mechabellum-newplayers](https://github.com/mordeng/mechabellum-newplayers) | Mobile-first companion for new players with counter explanations and a match helper. | Not stated | Recent activity (2026-07-22) |
| [MoritzGoeckel/MechabellumRecommender](https://github.com/MoritzGoeckel/MechabellumRecommender) | Web tool for recommending units. | Not stated | Stale (2023-04-11) |
| [mpeschina/MechabellumCounters](https://github.com/mpeschina/MechabellumCounters) | Streamlit tool that ranks counters to an enemy composition, with threat weights and selected tech variants. | GPL-3.0 | Recent activity (2026-10-13) |
| [pyguy12/mechabellum-composition-calculator](https://github.com/pyguy12/mechabellum-composition-calculator) | React assistant for choosing units against an opposing composition. | Not stated | Stale (2025-06-29) |
| [RealDeSusp/mechabellum_counter](https://github.com/RealDeSusp/mechabellum_counter) | Streamlit unit counter app. | Not stated | Stale (2025-03-02) |
| [RobinPeens/mechabellum](https://github.com/RobinPeens/mechabellum) | Standalone HTML counter tool based on RAT's counter list. | Not stated | Stale (2024-11-13) |
| [s-just/mechabellum-builder](https://github.com/s-just/mechabellum-builder) | Browser-based deployment board with JSON import and export. | MIT | Stale (2023-08-07) |
| [thricedev/mechabellum-breakpoint-matrix](https://github.com/thricedev/mechabellum-breakpoint-matrix) | Calculator for damage and combat breakpoints. | AGPL-3.0 | Stale (2023-07-08) |
| [Tiniqua/MechabellumUnitAnalyserTensorNN](https://github.com/Tiniqua/MechabellumUnitAnalyserTensorNN) | Work-in-progress neural-network experiment for recognizing battlefield units to feed a recommender. | Not stated | Stale (2025-03-19) |
| [Tiniqua/MechabellumUnitRecommender](https://github.com/Tiniqua/MechabellumUnitRecommender) | Python recommender based on unit cost, counters, and effectiveness. | Not stated | Stale (2025-03-19) |
| [ushigami/git_test](https://github.com/ushigami/git_test) | Japanese static counter and unit-package calculator with unit and composition guides. | Not stated | Recent activity (2026-08-31) |
| [x1pee/MechaAdvisor](https://github.com/x1pee/MechaAdvisor) | Project page for a Windows matchup assistant and deployment planner with an experimental live view. | Not stated | Recent activity (2026-10-23) |
| [yfui/mechabellum-assistant](https://github.com/yfui/mechabellum-assistant) | Static Chinese-language unit reference for recommended technologies, equipment, and counters. | Not stated | Recent activity (2026-11-08) |
| [yifeichen/mechabellum-matchup](https://github.com/yifeichen/mechabellum-matchup) | Angular unit matchup project with a bundled unit statistics table. | Not stated | Recent activity (2026-11-01) |

## Mods and overlays

| RepoName | Description | License | Status |
| --- | --- | --- | --- |
| [gue88who/MechaCommunityMod](https://github.com/gue88who/MechaCommunityMod) | In-game overlays for live battle and unit stats, plus post-game reports. | [MIT](https://github.com/gue88who/MechaCommunityMod/blob/HEAD/LICENSE) | Recent activity (2026-10-26) |
| [llxlzx/MechabellumFriendOverlay](https://github.com/llxlzx/MechabellumFriendOverlay) | MelonMod replacement for the in-game friends panel, with search, filters, sorting, and pinning. | Not stated | Recent activity (2026-09-22) |
| [llxlzx/MechabellumModManager](https://github.com/llxlzx/MechabellumModManager) | Windows desktop manager for mod libraries, profiles, and syncing to the game directory. | MIT | Recent activity (2026-10-17) |
| [llxlzx/MechabellumMods](https://github.com/llxlzx/MechabellumMods) | Community catalog used by Mechabellum Mod Manager to fetch mod manifests and files. | [Catalog terms and per-mod licenses](https://github.com/llxlzx/MechabellumMods/blob/HEAD/LICENSE) | Recent activity (2026-11-23) |
| [toasterparty/mechabellum-modding](https://github.com/toasterparty/mechabellum-modding) | Educational mod collection with custom starting formations. | MIT | Stale (2023-08-17) |

## Game data, replay corpora and references

| RepoName | Description | License | Status |
| --- | --- | --- | --- |
| [FogMoe/Mechabellum-Replays](https://github.com/FogMoe/Mechabellum-Replays) | Community-contributed replay corpus for noncommercial parser research, dataset creation, and model training. | [Noncommercial data policy](https://github.com/FogMoe/Mechabellum-Replays/blob/main/DATA_POLICY.md) | Recent activity (2026-07-10) |
| [GTX950L/mechabellum-encyclopedia](https://github.com/GTX950L/mechabellum-encyclopedia) | Chinese-language reference for units, technologies, economy, and match systems. | MIT | Recent activity (2026-09-24) |
| [LuckLuffy/MechabellumData](https://github.com/LuckLuffy/MechabellumData) | Tracks Steam balance announcements and updates a web display of unit stats. | Not stated | Recent activity (2026-10-19) |
| [mechstats/mech-data](https://github.com/mechstats/mech-data) | Extracted game entities indexed by the numeric IDs used in replay files. | Not stated | Stale (2025-10-23) |
| [qbisi/mechcore-replay](https://github.com/qbisi/mechcore-replay) | Native replays and converted battle documents organized by game build, plus tournament records. | Not stated | Recent activity (2026-11-27) |
| [Shooshte/mechabellum-scraper](https://github.com/Shooshte/mechabellum-scraper) | Python package for scraping Mechabellum data. | Not stated | Stale (2024-08-03) |

## Community utilities

| RepoName | Description | License | Status |
| --- | --- | --- | --- |
| [Heiko-H/mechabellum-ladder](https://github.com/Heiko-H/mechabellum-ladder) | Static Mechabellum ladder page. | Not stated | Recent activity (2026-08-29) |
| [MaximilianStockmann/mechabellum-roulette](https://github.com/MaximilianStockmann/mechabellum-roulette) | CLI that draws a random subset of the unit pool for challenges or handicaps. | Not stated | Stale (2025-05-28) |
| [MaxLinkerAlpha/bilibili-mechabellum-live](https://github.com/MaxLinkerAlpha/bilibili-mechabellum-live) | Records which Bilibili channels stream Mechabellum and when their broadcasts start. | Not stated | Recent activity (2026-11-24) |

## Community sites

These sites are listed by their public homepages. Status describes what could be confirmed about the site.

| Site | Description | License | Status |
| --- | --- | --- | --- |
| [Mechabellum Wiki](https://wiki.mbxmas.com/) | Community reference for units, game mechanics, and terminology. | Not verified | Online |
| [Mechabellum Companion](https://mechabellum-companion.netlify.app/) | Interactive unit counter calculator for enemy army compositions. | Not verified | Online |
| [Sasha Learns](https://sashalearns.com/) | Match results and a [replay archive](https://sashalearns.com/results?view=matches&window=50). Replay downloads require an account and can contain player identifiers. | Not verified | Archive reachable |
