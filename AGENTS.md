# Tactibellum

Local-first Mechabellum replay analyzer and live match assistant in Rust (Leptos/WASM web + Tauri desktop).

## Docs routing

| Topic | Location |
| --- | --- |
| Domain terms & formats | [docs/internals/00_glossary.md](docs/internals/00_glossary.md) |
| Architecture, crates & roadmap | [docs/internals/01_architecture.md](docs/internals/01_architecture.md) |
| Combat simulation, ML, recommendations and coaching milestones | [docs/internals/02_coaching.md](docs/internals/02_coaching.md) |
| Upstream simulator reference and differential testing | [docs/internals/03_mechcore.md](docs/internals/03_mechcore.md) |
| Independent engine behavior and acceptance cases | [docs/internals/04_engine_spec.md](docs/internals/04_engine_spec.md) |
| Ranked external references and integration priorities | [docs/research/README.md](docs/research/README.md) |
| Local setup, checks & fixtures | [docs/operations/00_development.md](docs/operations/00_development.md) |
| Linux AppImage releases & signing | [docs/operations/01_appimage-release.md](docs/operations/01_appimage-release.md) |

## Project rules

- Read [docs/internals/01_architecture.md](docs/internals/01_architecture.md) before starting a roadmap phase. Keep changes within one phase or a defined slice, and verify its milestone before starting the next.
- Keep replay parsing, state reconstruction, catalog lookup, analysis, and export in the framework-free crates under `crates/core/`. They must build for `wasm32-unknown-unknown`. Keep Leptos, Tauri, and browser APIs out of them.
- Use the current catalog for live play. Support build 2340 for historical replay and tournament import, keeping it separate from current training and benchmark results. Verify replay fields and game IDs against real samples of that build. Keep unknown IDs representable as typed fallbacks.
- Use any public code, data, or documentation that helps. Adapt what you take to this code base's architecture and style instead of copying it verbatim. Build tooling you need into the workspace rather than depending on outside checkouts.
- Keep replay data on the device. Fixtures contain replacement player names and IDs only. Use original project assets and the design tokens in `apps/web/style.css`.
- Bound heavy local jobs such as asset extraction or large corpus scans. Give them only the input files they need, write results to disk in steps, and run them under a memory limit, for example `systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 <command>`. An unbounded job can exhaust system memory and take down the agent session with it.

## Verification before handoff

Run `just check-all` (or the equivalent commands in [docs/operations/00_development.md](docs/operations/00_development.md)):

1. `(cd apps/web && trunk build --release)` (must run first, since `tb-desktop` embeds `apps/web/dist`).
2. `cargo fmt --all -- --check`
3. `cargo clippy --workspace --all-targets -- -D warnings`
4. `cargo clippy --workspace --exclude tb-tools --exclude tb-ingest --exclude tb-desktop --target wasm32-unknown-unknown -- -D warnings`
5. `cargo test --workspace`

`tb-desktop` requires WebKitGTK 4.1, GTK 3, and librsvg development packages on Linux. Check changed UI flows at desktop and mobile sizes with keyboard input.
