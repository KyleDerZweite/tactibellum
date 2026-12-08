<p align="center">
  <img src="apps/desktop/icons/icon.png" width="96" height="96" alt="Tactibellum icon" />
</p>

# Tactibellum

[![CI](https://github.com/KyleDerZweite/tactibellum/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/KyleDerZweite/tactibellum/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Tactibellum is a Mechabellum replay analyzer written in Rust. It reads `.grbr` replays on your device, rebuilds every deployment round and reads the recorded fight results, reactor HP and damage. One code base will build a web client and a desktop client for Windows and Linux. [docs/architecture.md](docs/architecture.md) describes the design and the roadmap.

The web client currently reads one replay and shows each round's fight result, reactor HP, damage dealt, units and supply spent. It also reports consistency problems and IDs missing from the bundled catalog. Replay files never leave the browser. The analysis crate computes round metrics, rule findings, counter recommendations, damage breakpoints and shareable analysis boards; the interface for them follows in Phase 2.

## Download

- **Linux (`x86_64` AppImage):** Download the latest signed AppImage from [GitHub Releases](https://github.com/KyleDerZweite/tactibellum/releases/latest), make it executable (`chmod +x Tactibellum_*_amd64.AppImage`), and run it from a writable folder. Updates are verified and applied automatically in the background for the next launch. See [Linux AppImage releases](docs/appimage-release.md) for details.
- **Windows:** Support coming soon.

## Run locally

Install Rust with rustup and install [Trunk](https://trunkrs.dev/). Rustup selects the Rust version and WebAssembly target pinned in [rust-toolchain.toml](rust-toolchain.toml).

### Web app

From the repository root, start the development server and open <http://localhost:8080/>.

```sh
cd apps/web
trunk serve
```

In the app, open [fixtures/replays/ranked-2379.grbr](fixtures/replays/ranked-2379.grbr) or one of your own replays.

### Desktop app

Install the Tauri 2 CLI with `cargo install tauri-cli --version '^2' --locked`. On Linux, install the WebKitGTK 4.1, GTK 3 and librsvg development packages. On Debian and Ubuntu, these packages are `libwebkit2gtk-4.1-dev`, `libgtk-3-dev` and `librsvg2-dev`.

From the repository root, run the following commands. Tauri starts Trunk on port 1420 and opens the desktop window.

```sh
cd apps/desktop
cargo tauri dev
```

See [Linux AppImage releases](docs/appimage-release.md) for installing, updating and building signed test releases.

## Development

Build the web app before running workspace checks. The desktop crate embeds the web build.

```sh
(cd apps/web && trunk build --release)
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --exclude tb-tools --exclude tb-ingest --exclude tb-desktop --target wasm32-unknown-unknown -- -D warnings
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

The reader supports game builds 2379 (version 2.1.0.2.2379) and 2386, which kept the same replay format, and rejects replays from other builds. Both use the 2.1.0.2.2379 catalog. It accepts BattleRecord XML and native files that wrap UTF-8 XML, up to 8 MiB, and rejects DTDs and entity declarations. Fixtures in [fixtures/replays](fixtures/replays) are anonymized with the reader's `anonymize` example, which keeps only the XML and replaces player IDs, player names, the match ID and the start time. Keep your own replays outside the repository.

```sh
cargo run -p tb-grbr --example anonymize -- <replay.grbr> fixtures/replays/<name>.grbr
```

## License

Tactibellum is an unofficial fan project. It has no affiliation with or endorsement from Game River or Dreamhaven. Mechabellum belongs to its respective rights holders. Tactibellum's source code is available under the [MIT License](LICENSE).

## References

- [Mechabellum Wiki](https://wiki.mbxmas.com/)
- [mechcore](https://github.com/qbisi/mechcore)
- [mechabellum-rs](https://github.com/jtk18/mechabellum-rs)
- [mechabellum_replay_parser](https://github.com/ShotgunCrocodile/mechabellum_replay_parser)

## Acknowledgments

Thanks to [jtk18/mechabellum-rs](https://github.com/jtk18/mechabellum-rs) for replay parser and mechanics insights, to [FogMoe/Mechabellum](https://github.com/FogMoe/Mechabellum) for its analytics and win-probability modeling ideas, and to mechabellum-companion for its community ecosystem work and inspiration.
