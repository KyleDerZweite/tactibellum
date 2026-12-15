# Contributing to Tactibellum

Thanks for helping improve Tactibellum.

## Before you start

1. Read [docs/internals/01_architecture.md](docs/internals/01_architecture.md) to understand the workspace boundaries and roadmap phases. For combat, ML or recommendation changes, follow the [coaching milestones](docs/internals/02_coaching.md) and [evaluation procedure](docs/operations/00_development.md#engine-evaluation).
2. Follow the setup instructions in [docs/operations/00_development.md](docs/operations/00_development.md).
3. Keep core logic (`crates/core/`) framework-free and `wasm32-unknown-unknown` compatible.
4. Never commit raw personal replays. Anonymize fixtures with `cargo run -p tb-grbr --example anonymize -- <in> <out>`.

## Quality gates

Run the full local check suite before opening a pull request:

```sh
just check-all
```

This matches CI: `trunk build --release` in `apps/web`, `cargo fmt --all -- --check`, native and `wasm32` `cargo clippy -- -D warnings`, and `cargo test --workspace`.
