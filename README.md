# Tactibellum

[![CI](https://github.com/KyleDerZweite/tactibellum/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/KyleDerZweite/tactibellum/actions/workflows/ci.yml)
[![GitHub Pages](https://github.com/KyleDerZweite/tactibellum/actions/workflows/deploy-pages.yml/badge.svg?branch=main)](https://github.com/KyleDerZweite/tactibellum/actions/workflows/deploy-pages.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Tactibellum is a Mechabellum analysis board and local replay viewer. Arrange mechs, check range and arrival timing, and share the setup. Open a `.grbr` replay to review deployment rounds, compare economy and positioning, or copy a round to the analysis board. Replay files stay on your device. [Open Tactibellum on GitHub Pages](https://kylederzweite.github.io/tactibellum/).

## Analysis board

Open **Analysis Board** to place units on the standard 1v1 map. Drag a unit or set its coordinates in the inspector. Set levels, techs, and equipment for each unit. To start from a replay, select **Edit this round in Analysis Board** in the replay viewer.

- **Timing** estimates straight-line arrival and when a moving unit enters its range of the goal. The table compares arrival times to the first chaff unit or, when no chaff estimate is available, the first unit. The estimate uses map units and base movement, with supported range and speed effects.
- **Damage breakpoints** report first-hit damage, hits to defeat, and elapsed time for one attacker and one stationary target. The model includes supported burst, beam ramp and armor effects. The inspector explains its assumptions.
- **Copy board link** puts unit types, placements, loadouts, and catalog version in a URL fragment. A recipient can open the same board without an account. The link contains no replay file, player identifiers, or replay history.

## Unit reference and counter analysis

Use **Search** or press **Ctrl+K** or **Command+K** to open a view, look up a unit, or jump to a technology. Include a unit name to narrow technologies that several units share.

**Unit reference** filters the roster by name, role, unit domain, and recruit cost. It shows base stats, level scaling, tech prices, strategy notes, matchups, and units that fill missing roles. Read the linked wiki article for full tech effects and community guides. The [reference values](data/unit-reference/2.0.0.5.2340.json) use the pinned game build. Death Knell can be added to a counter analysis by hand.

**Counter analysis** ranks responses to an enemy army. Add squads directly or use **Find counters for** below a replay board or on the Analysis Board. The report explains which enemies each recommendation addresses, which picks are risky, where a cheap screen helps, and how much supply a response could cost. It uses level 1 stats and base targeting at neutral positioning. **Copy counter link** shares the catalog version and squad counts in the URL fragment. Ratings stay on the current device.

## Development

Use Node.js 24 and the pnpm version declared in [package.json](package.json).

```sh
pnpm install --frozen-lockfile
pnpm dev
```

The Rust workspace uses the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml). [docs/architecture.md](docs/architecture.md) describes the migration. The browser build in `apps/web` needs [Trunk](https://trunkrs.dev/).

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd apps/web && trunk serve
```

```sh
pnpm typecheck
pnpm lint
pnpm test
VITE_BASE_PATH=/tactibellum/ pnpm build
VITE_BASE_PATH=/tactibellum/ pnpm preview
```

## Hosting

For GitHub Pages, select **GitHub Actions** under **Settings → Pages → Build and deployment**. Pushes to `main` run the checks and deploy the resulting `dist/` artifact under the repository path.

For self-hosting, build the image and open http://localhost:8080/.

```sh
docker build -t tactibellum .
docker run --rm -p 8080:80 tactibellum
```

## License

Tactibellum is an unofficial fan project. It has no affiliation with or endorsement from Game River or Dreamhaven. Mechabellum belongs to its respective rights holders. Tactibellum's source code is available under the [MIT License](LICENSE). The bundled Rajdhani and Oxanium fonts are licensed under the SIL Open Font License 1.1; see [public/licenses](public/licenses).

## Replay format and fixtures

Choose or drop one `.grbr` file, or use **Try demo match**. Browse rounds with the arrow keys on the board. Select a chart round or **Show on board** in Rule Findings to jump to that round. Use **Overview** to record the winner manually. **Action Log** shows ordered deployment actions. **Raw JSON** shows the reconstructed snapshot or the source records. Its unknown ID template contains patch and catalog IDs and omits player names.

Select a mech to see its replay details and patch data in the unit inspector. **Read Wiki** opens the linked article in the viewer and offers an external link. The article loads from the community wiki when you open it. The board and inspector use original unit marks and the bundled patch catalog.

The demo uses a synthetic nine-round match. The replay reader accepts BattleRecord XML and native files that wrap UTF-8 XML, up to 8 MiB. The board shows round fight results when both players' records agree. Recorded deployment concessions can set the winner automatically. You can override the winner in Overview.

## Credits

Thanks to these projects and communities:

- [mechabellum-rs](https://github.com/jtk18/mechabellum-rs) by Jason Kiniry, for its replay format research, fight-result and consistency rules, and replay captures. The replay fixtures taken from it carry [its MIT notice](fixtures/replays/LICENSE.jtk18.txt).
- [mechcore](https://github.com/qbisi/mechcore) by qbisi, for the build 2340 [game configuration](https://github.com/qbisi/mechcore/tree/c6326dae74da9542e03c34da0c0b8066be193ae6/config) and the [simulator](https://github.com/qbisi/mechcore/tree/39599c09cd0de4b9cbd3fe92b121e98721583f6e) behind the catalog, unit reference and combat models.
- [mechabellum_replay_parser](https://github.com/ShotgunCrocodile/mechabellum_replay_parser), for replay field references.
- [mech-data](https://github.com/mechstats/mech-data/tree/ac0f0e833ff2a4ea89fa899582982dc661dd03a8/data/1.8.0.3) and [FogMoe's unit lookup](https://github.com/FogMoe/Mechabellum/blob/4d6379abbcd0cda30146dfc3749341876e4b8d25/src/mechabellum/collector/unit_catalog.py), for legacy IDs.
- The [Mechabellum Wiki](https://wiki.mbxmas.com/), for the unit articles the app links to and the Death Knell reference values.

More projects are listed under [community tools](community-tools.md).
