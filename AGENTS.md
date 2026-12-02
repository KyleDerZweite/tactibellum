# Tactibellum

- Read [docs/architecture.md](docs/architecture.md) before starting a roadmap phase. Keep changes within one phase or a defined slice, and verify its milestone before starting the next.
- Keep replay parsing, state reconstruction, catalog lookup, analysis and export in the framework-free crates under `crates/core/`. They must build for `wasm32-unknown-unknown`. Keep Leptos, Tauri and browser APIs out of them.
- Support only the current game build. Verify replay fields and game IDs against real samples of that build. Keep unknown IDs representable as typed fallbacks.
- Use any public code, data or documentation that helps. Adapt what you take to this code base's architecture and style instead of copying it verbatim. Build tooling you need into the workspace rather than depending on outside checkouts.
- Keep replay data on the device. Fixtures contain replacement player names and IDs only. Use original project assets and the design tokens in `apps/web/style.css`.
- Before handoff, run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy --workspace --exclude tb-tools --exclude tb-ingest --target wasm32-unknown-unknown -- -D warnings`, `cargo test --workspace`, and `trunk build --release` in `apps/web`. Check changed UI flows at desktop and mobile sizes with keyboard input.
- Bound heavy local jobs such as asset extraction or large corpus scans. Give them only the input files they need, write results to disk in steps, and run them under a memory limit, for example `systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 <command>`. An unbounded job can exhaust system memory and take down the agent session with it.
