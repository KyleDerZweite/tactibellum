<p align="center">
  <img src="apps/desktop/icons/icon.png" width="96" height="96" alt="Tactibellum icon" />
</p>

<h1 align="center">Tactibellum</h1>

<p align="center">
  Local-first Mechabellum replay analyzer and live match assistant written in Rust.
</p>

<p align="center">
  <a href="docs/internals/01_architecture.md">Architecture</a> ·
  <a href="docs/operations/00_development.md">Development</a> ·
  <a href="https://github.com/KyleDerZweite/tactibellum/releases/latest">Releases</a> ·
  <a href="docs/operations/01_appimage-release.md">AppImage Guide</a>
</p>

![Tactibellum dashboard showing match statistics and an anonymized replay history](docs/assets/dashboard.png)

Tactibellum is a desktop-first, local-first `.grbr` replay analyzer and live match assistant for Mechabellum. One Rust code base builds the Tauri desktop app and a WebAssembly web client. Replay files never leave your machine.

- **Replay & Live analysis:** Rebuilds every deployment round, recorded fight result, reactor HP, damage, units, and supply spent. Counter and Live rank responses by matchups, army composition, and available supply.
- **Simulator & Coach (desktop):** Edit deployments in [Simulator](docs/simulator.md) for fast comparisons, replay 1v1 baselines under build 2386 rules, and run **Coach** to compare extra plays against saving supply.

## Download

- **Linux (`x86_64` AppImage):** Download the latest signed AppImage from [GitHub Releases](https://github.com/KyleDerZweite/tactibellum/releases/latest), run `chmod +x Tactibellum_*_amd64.AppImage`, and launch it from a writable folder. Updates verify and apply automatically. See [Linux AppImage releases](docs/operations/01_appimage-release.md).
- **Windows:** Support coming soon.

## Contributing

Building something similar? Consider contributing upstream. Humans and coding agents can start with the [contribution guide](CONTRIBUTING.md) and [agent workflow](AGENTS.md).

## Quickstart

Install Rust via `rustup` ([rust-toolchain.toml](rust-toolchain.toml)), [Trunk](https://trunkrs.dev/), and [just](https://github.com/casey/just) (see [docs/operations/00_development.md](docs/operations/00_development.md) for full setup and Docker self-hosting).

```sh
# Desktop app (Linux: requires WebKitGTK 4.1, GTK 3, librsvg dev packages + tauri-cli)
just dev-desktop

# Web app (http://localhost:8080/)
just dev-web

# Full CI-parity check
just check-all
```

Open [fixtures/replays/ranked-2379.grbr](fixtures/replays/ranked-2379.grbr) or one of your own replays to try it out.

## Replay benchmarks

The [round archive](data/corpus/README.md) holds 2,562 tournament matches and 127 local matches in compressed JSONL (not auto-loaded by the desktop app). Build 2340 historical imports are supported separately via [Import historical tournaments](docs/operations/00_development.md#import-historical-tournaments). See the [ranked project survey](docs/research/README.md) for external references.

## License

Tactibellum is an unofficial fan project with no affiliation with or endorsement from Game River or Dreamhaven. Mechabellum belongs to its respective rights holders. Original code is [GPL-3.0-only](LICENSE). Original documentation prose is [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). See [scope and credits](NOTICES.md).

## References & Acknowledgments

- [Mechabellum Wiki](https://wiki.mbxmas.com/)
- [mechcore](https://github.com/qbisi/mechcore) by qbisi, detailed combat engine
- [mechcore-replay](https://github.com/qbisi/mechcore-replay) by qbisi, tournament archive
- [mechabellum-rs](https://github.com/jtk18/mechabellum-rs): replay parser and mechanics insights
- [mechabellum_replay_parser](https://github.com/ShotgunCrocodile/mechabellum_replay_parser)
- [FogMoe/Mechabellum](https://github.com/FogMoe/Mechabellum): analytics and win-probability modeling ideas
- `mechabellum-companion`: community ecosystem work and inspiration
