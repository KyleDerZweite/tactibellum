# Contributing to Tactibellum

Start with [existing issues](https://github.com/KyleDerZweite/tactibellum/issues). For a local diagnostic draft, run `just triage` or pass `triage --agent` to the desktop binary. This works before the window opens. Check the draft, add a minimal reproduction and use the [triage report form](https://github.com/KyleDerZweite/tactibellum/issues/new?template=via_triage.yml) if you have a diagnosis. No information is posted automatically.

## Before you start

1. Start at [docs/README.md](docs/README.md) and [docs/internals/01_architecture.md](docs/internals/01_architecture.md) to understand workspace boundaries and roadmap phases. For combat, ML or recommendation changes, follow the [coaching milestones](docs/internals/02_coaching.md) and [evaluation procedure](docs/operations/00_development.md#engine-evaluation).
2. Follow the setup instructions in [docs/operations/00_development.md](docs/operations/00_development.md). Tactibellum is desktop-first (Tauri desktop + WASM web).
3. Keep core logic (`crates/core/`) framework-free and `wasm32-unknown-unknown` compatible.
4. Never commit raw personal replays. Anonymize fixtures with `cargo run -p tb-grbr --example anonymize -- <in> <out>`.

## Humans and coding agents

If your project needs a feature that would also help Tactibellum users, consider contributing it upstream. Humans and coding agents can start with a reproduction, a test or a focused patch. If you are working with an agent, review [AGENTS.md](AGENTS.md) for repository rules and verification steps.

- **Triage & reproduction:** Confirm the issue against current `main` and an anonymized fixture or failing test before proposing a fix. State the surface (desktop AppImage, local desktop build, web app, or core crate) and Mechabellum build number.
- **Pull requests:** Keep changes focused on a single issue or slice, link the related issue, and document the exact commands and checks you ran.

## Quality gates

Run the fast local check before opening a pull request:

```sh
just check-changed
```

`just check-all` runs everything CI does.

Every pull request runs the CI gate in [`.github/workflows/ci.yml`](.github/workflows/ci.yml); the workflow also supports manual dispatch and runs as the AppImage release verification job. Backend services, ML training and the separate website live in private `tactibellum-cloud`. The app checks cover the `tb-web`/`tb-search` Mechcore dependency boundary, `trunk build --release --locked` in `apps/web`, `cargo fmt --all -- --check`, native and `wasm32` Clippy with `--locked` and warnings denied, and `cargo test --locked --workspace`.
