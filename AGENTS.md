# Tactibellum

Tactibellum is moving from the TypeScript app in `src/` to a Rust workspace. [docs/architecture.md](docs/architecture.md) describes the target and the current migration state.

- Read [PROJECT_SPEC.md](PROJECT_SPEC.md) and [docs/architecture.md](docs/architecture.md) before starting a roadmap phase. Keep changes within one phase or a defined slice, and verify its milestone before starting the next.
- Keep replay parsing, state reconstruction, patch data lookup, analytics, and export framework-free: in `crates/core/` for Rust and `src/core/` for the TypeScript app. Core crates must build for `wasm32-unknown-unknown`. Keep Leptos, React and browser APIs in the UI.
- Verify replay fields and game IDs against real samples or documented references. Keep unknown IDs representable as typed fallbacks.
- Keep replay data on the device. Fixtures contain replacement player names and IDs only. Use original project assets and the design tokens in `src/styles/tokens.css`.
- Rust checks: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy --workspace --target wasm32-unknown-unknown -- -D warnings`, `cargo test --workspace`, and `trunk build --release` in `apps/web`.
- TypeScript checks: `pnpm typecheck`, `pnpm lint`, `pnpm test`, and `VITE_BASE_PATH=/tactibellum/ pnpm build`.
- Run the checks for every part you change before handoff. Check changed UI flows at desktop and mobile sizes with keyboard input.
