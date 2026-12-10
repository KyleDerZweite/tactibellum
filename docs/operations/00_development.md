# Development

Local setup, development servers, quality gates, self-hosting, and replay fixtures.

## Prerequisites

- **Rust:** Install via [rustup](https://rustup.rs/). The pinned toolchain (`1.100.0`), `rustfmt`, `clippy`, and `wasm32-unknown-unknown` target are configured in [rust-toolchain.toml](../../rust-toolchain.toml).
- **Trunk:** Install [Trunk](https://trunkrs.dev/) (CI uses `v0.22.2`).
- **just:** Optional task runner for the [justfile](../../justfile) recipes (`cargo install just` or system package).
- **Desktop (Linux):** Install Tauri 2 CLI (`cargo install tauri-cli --version '^2' --locked`) and system dev packages (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev` on Debian/Ubuntu).

Check installed tools with:

```sh
just setup
```

## Run locally

### Web app

Starts Trunk on <http://localhost:8080/>:

```sh
just dev-web
# or: (cd apps/web && trunk serve)
```

Open [fixtures/replays/ranked-2379.grbr](../../fixtures/replays/ranked-2379.grbr) or one of your own replays in the browser.

### Desktop app

Starts Tauri (which launches Trunk on port 1420) and opens the desktop window:

```sh
just dev-desktop
# or: (cd apps/desktop && cargo tauri dev)
```

## Quality gates

Always build the web frontend before running workspace checks, because `tb-desktop` embeds `apps/web/dist` at compile time.

```sh
# Fast local check
just check-changed

# Full CI-parity check (trunk build --release, fmt, clippy native + wasm32, test)
just check-all
```

Without `just`, run the CI sequence directly:

```sh
(cd apps/web && trunk build --release)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --exclude tb-tools --exclude tb-ingest --exclude tb-desktop --target wasm32-unknown-unknown -- -D warnings
cargo test --workspace
```

Print a replay summary from the CLI:

```sh
cargo run -p tb-grbr --example summary -- fixtures/replays/ranked-2379.grbr
```

## Self-hosting

Build and run the static web image on <http://localhost:8080/>:

```sh
docker build -t tactibellum .
docker run --rm -p 8080:80 tactibellum
```

## Replays and fixtures

The reader supports game builds `2367`, `2379` (`2.1.0.2.2379`), and `2386` (same format, `2379` catalog) and rejects replays from other builds. It accepts `BattleRecord` XML and native binary wrappers up to 8 MiB, rejecting DTDs and entity declarations.

Fixtures in [fixtures/replays](../../fixtures/replays) are anonymized with the `anonymize` example, which strips the binary wrapper and replaces player IDs, player names, match ID, and start time. Keep personal replays outside the repository (or under ignored `data/local-replays/`).

```sh
cargo run -p tb-grbr --example anonymize -- <replay.grbr> fixtures/replays/<name>.grbr
```
