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

Tactibellum reads `.grbr` replays on your device, rebuilds every deployment round, and inspects recorded fight results, reactor HP, damage, units, and supply spent. One Rust code base builds both a WebAssembly web client and a Tauri desktop client. Replay files never leave your machine.

## Round estimates and recommendations

Counter and Live rank responses using matchups, army composition and available supply. For the leading options, the calculator can estimate how adding a squad or researching a tech changes the round forecast. These estimates depend on placement. During live play, check the estimated positions on the board and correct them when you can.

In [Simulator](docs/simulator.md), edit a deployment for a fast comparison or choose **Simulate baseline (detailed)** on desktop to replay the original 1v1 fight under build 2386 rules. Only the original fight has a recorded result. On desktop, **Coach** compares extra plays with saving supply in Live and Simulator. It shows the average and worst reactor damage margin across completed scenarios.

## Download

- **Linux (`x86_64` AppImage):** Download the latest signed AppImage from [GitHub Releases](https://github.com/KyleDerZweite/tactibellum/releases/latest), run `chmod +x Tactibellum_*_amd64.AppImage`, and launch it from a writable folder. Updates verify and apply automatically for the next launch. See [Linux AppImage releases](docs/operations/01_appimage-release.md).
- **Windows:** Support coming soon.

## Quickstart

Install Rust via `rustup` (uses [rust-toolchain.toml](rust-toolchain.toml)), [Trunk](https://trunkrs.dev/), and [just](https://github.com/casey/just) (or run the underlying commands directly from [docs/operations/00_development.md](docs/operations/00_development.md)).

```sh
# Web app (http://localhost:8080/)
just dev-web

# Desktop app (Linux: requires WebKitGTK 4.1, GTK 3, librsvg dev packages + tauri-cli)
just dev-desktop

# Full CI-parity check
just check-all
```

In the app, open [fixtures/replays/ranked-2379.grbr](fixtures/replays/ranked-2379.grbr) or one of your own replays. For Docker self-hosting, replay anonymization, and detailed setup, see [docs/operations/00_development.md](docs/operations/00_development.md).

## Replay benchmarks

The [round archive](data/corpus/README.md) contains 2,562 tournament matches and 127 local matches in two compressed JSONL files. Each line contains one round. The desktop app does not load or update this dataset automatically.

The replay reader also accepts build 2340. To turn the archived tournament YAML into a single local JSONL file with one row per played round, see [Import historical tournaments](docs/operations/00_development.md#import-historical-tournaments). Historical data stays separate from current model training.

See the [ranked project survey](docs/research/README.md) for simulator, replay, ML and companion app references.

## License

Tactibellum is an unofficial fan project with no affiliation with or endorsement from Game River or Dreamhaven. Mechabellum belongs to its respective rights holders. Source code is available under the [MIT License](LICENSE).

## References & Acknowledgments

- [Mechabellum Wiki](https://wiki.mbxmas.com/)
- [mechcore](https://github.com/qbisi/mechcore) by qbisi, detailed combat engine
- [mechcore-replay](https://github.com/qbisi/mechcore-replay) by qbisi, tournament archive
- [mechabellum-rs](https://github.com/jtk18/mechabellum-rs): replay parser and mechanics insights
- [mechabellum_replay_parser](https://github.com/ShotgunCrocodile/mechabellum_replay_parser)
- [FogMoe/Mechabellum](https://github.com/FogMoe/Mechabellum): analytics and win-probability modeling ideas
- `mechabellum-companion`: community ecosystem work and inspiration
