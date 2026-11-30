# Tactibellum

[![CI](https://github.com/KyleDerZweite/tactibellum/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/KyleDerZweite/tactibellum/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Tactibellum is a Mechabellum replay analyzer written in Rust. It reads `.grbr` replays on your device, rebuilds every deployment round and reads the recorded fight results, reactor HP and damage. One code base will build a web client and a desktop client for Windows and Linux. [docs/architecture.md](docs/architecture.md) describes the design and the roadmap.

The web client currently reads one replay and shows each round's fight result, reactor HP, damage dealt, units and supply spent. It also reports consistency problems and IDs missing from the bundled catalog. Replay files never leave the browser.

## Development

The workspace uses the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml). The web client needs [Trunk](https://trunkrs.dev/).

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --target wasm32-unknown-unknown -- -D warnings
cd apps/web && trunk serve
```

Print a replay summary with the reader's example:

```sh
cargo run -p tb-grbr --example summary -- fixtures/replays/ranked-2379.grbr
```

## Self-hosting

Build the image and open http://localhost:8080/.

```sh
docker build -t tactibellum .
docker run --rm -p 8080:80 tactibellum
```

## Replays and fixtures

The reader accepts BattleRecord XML and native files that wrap UTF-8 XML, up to 8 MiB. It rejects DTDs and entity declarations. Fixtures in [fixtures/replays](fixtures/replays) use replacement player names and IDs. Keep your own replays outside the repository.

## License

Tactibellum is an unofficial fan project. It has no affiliation with or endorsement from Game River or Dreamhaven. Mechabellum belongs to its respective rights holders. Tactibellum's source code is available under the [MIT License](LICENSE).

## Credits

Thanks to these projects and communities:

- [mechabellum-rs](https://github.com/jtk18/mechabellum-rs) by Jason Kiniry, for its replay format research, fight-result and consistency rules, and replay captures. The replay fixtures taken from it carry [its MIT notice](fixtures/replays/LICENSE.jtk18.txt).
- [mechcore](https://github.com/qbisi/mechcore) by qbisi, for the build 2340 [game configuration](https://github.com/qbisi/mechcore/tree/c6326dae74da9542e03c34da0c0b8066be193ae6/config) and the [simulator](https://github.com/qbisi/mechcore/tree/39599c09cd0de4b9cbd3fe92b121e98721583f6e) behind the bundled catalog and unit reference.
- [mechabellum_replay_parser](https://github.com/ShotgunCrocodile/mechabellum_replay_parser), for replay field references.
- [mech-data](https://github.com/mechstats/mech-data/tree/ac0f0e833ff2a4ea89fa899582982dc661dd03a8/data/1.8.0.3) and [FogMoe's unit lookup](https://github.com/FogMoe/Mechabellum/blob/4d6379abbcd0cda30146dfc3749341876e4b8d25/src/mechabellum/collector/unit_catalog.py), for legacy IDs.
- The [Mechabellum Wiki](https://wiki.mbxmas.com/), for the unit articles the unit notes link to.

More projects are listed under [community tools](community-tools.md).
