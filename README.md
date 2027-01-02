<p align="center">
  <img src="apps/desktop/icons/icon.png" width="96" height="96" alt="Tactibellum icon" />
</p>

<h1 align="center">Tactibellum</h1>

<p align="center">
  Mechabellum companion app for Linux and Windows · Replay coaching and live counter tracking
</p>

<p align="center">
  <a href="docs/internals/06_grbr.md">GRBR coverage</a> ·
  <a href="docs/internals/01_architecture.md">Architecture</a> ·
  <a href="docs/operations/00_development.md">Development</a> ·
  <a href="https://github.com/KyleDerZweite/tactibellum/releases/latest">Releases</a> ·
  <a href="docs/operations/01_appimage-release.md">AppImage Guide</a>
</p>

![Tactibellum dashboard showing match statistics and an anonymized replay history](docs/assets/dashboard.png)

Tactibellum reads Mechabellum `.grbr` replays from your game folder, reconstructs each round and compares unit counters, placements and purchases. The desktop app runs locally. The browser client stores imported files on your device.

| Replay analytics | Counter guide | Armory |
| --- | --- | --- |
| ![Analytics showing win rates, unit tiers and opening heatmaps](docs/assets/analytics.png) | ![Counter guide comparing unit compositions](docs/assets/counter.png) | ![Armory listing every unit with its portrait and cost](docs/assets/armory.png) |

- **Replay & Live analysis:** Rebuilds every deployment round, recorded fight result, reactor HP, damage, units, and supply spent, with 2v2 team grouping, 4-player FFA seats (plus central AI only when observed), and desktop **Rescan** to re-index local replays. Counter and Live rank responses by matchups, army composition, and available supply.
- **Live counters and Replay Coach (desktop):** Powered by Mechcore on desktop only (web has no fight engine). **Live** runs automatic projected 1v1 simulations with loading and retry, and **Replay → Counters** ranks extra plays for a recorded duel against saving supply via native comparisons. See [Coaching roadmap](docs/internals/02_coaching.md).

## Why Tactibellum

Tactibellum answers one question: what to buy or place next against this army. It rebuilds your boards from the replay or the live log, then ranks legal plays with the pinned Mechcore engine instead of a static counter table. Everything runs on your machine, without an account. Your matches stay there unless you turn on match sharing in the desktop settings.

## Download

- **Linux (`x86_64` AppImage):** Download the latest signed AppImage from [GitHub Releases](https://github.com/KyleDerZweite/tactibellum/releases/latest), run `chmod +x Tactibellum_*_amd64.AppImage`, and launch it from a writable folder. Updates verify and apply automatically. [Nightly builds](https://github.com/KyleDerZweite/tactibellum/releases) are published as pre-releases. Switch the channel under Settings → App updates. See [Linux AppImage releases](docs/operations/01_appimage-release.md).
- **Windows:** Builds in CI, not released yet. See the [Windows support plan](docs/operations/02_windows-release.md) and [issue #17](https://github.com/KyleDerZweite/tactibellum/issues/17).

## Contributing

Building something similar? Consider contributing upstream. Humans and coding agents can start with the [contribution guide](CONTRIBUTING.md) and [agent workflow](AGENTS.md).

## Development

After [setup](docs/operations/00_development.md), run `just dev-desktop` to launch the app or `just triage` for a local diagnostic draft. Try the [sample replay](fixtures/replays/ranked-2379.grbr).

## Mechabellum AI research

Backend APIs, ML training, surrogate/policy/self-play experiments and the separate website live in private `tactibellum-cloud` (see [docs/README.md](docs/README.md)). This app consumes only the checked-in runtime models under [`models/`](models/).

## Replay benchmarks

The [round archive](data/corpus/README.md) holds 2,562 tournament matches and 127 local matches in compressed JSONL (not auto-loaded by the desktop app). Build 2340 historical imports are supported separately via [Import historical tournaments](docs/operations/00_development.md#import-historical-tournaments). See the [ranked project survey](docs/research/README.md) for external references.

## License

Tactibellum is an unofficial fan project with no affiliation with or endorsement from Game River or Dreamhaven. Mechabellum belongs to its respective rights holders. Original code is [MIT](LICENSE). Original documentation prose is [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). See [scope and credits](NOTICES.md).

## References & Acknowledgments

- [T3 Code](https://github.com/pingdotgg/t3code) for the local diagnostics and issue triage workflow
- [Mechabellum Wiki](https://wiki.mbxmas.com/)
- [mechabellum-rs](https://github.com/jtk18/mechabellum-rs): replay parser and mechanics insights
- [mechabellum_replay_parser](https://github.com/ShotgunCrocodile/mechabellum_replay_parser)
- [FogMoe/Mechabellum](https://github.com/FogMoe/Mechabellum): analytics and win-probability modeling ideas
- [mechabellum-companion](https://mechabellum-companion.netlify.app/): community ecosystem work and inspiration

### qbisi's Mechcore Ecosystem

Special thanks to [qbisi](https://github.com/qbisi) for allowing Tactibellum to use and build on his public Mechabellum projects — full credit for the combat engine, rule packs, and tournament archive goes to him:

- [mechcore](https://github.com/qbisi/mechcore): deterministic combat engine, recording toolkit and battle player
- [mechpacks](https://github.com/qbisi/mechpacks): standalone ModPack rule-pack registry and `.mpack` distribution
- [mechcore-replay](https://github.com/qbisi/mechcore-replay): collected Mechabellum match documents and tournament archive
- [mechbench](https://github.com/qbisi/mechbench): interactive battle workbench and MCP app for `mechcore`
