set shell := ["bash", "-euo", "pipefail", "-c"]

# List available recipes
default:
    @just --list

# Check required local tools and Linux desktop libraries
setup:
    @echo "Checking required tools..."
    @rustup show active-toolchain
    @command -v trunk >/dev/null || { echo "Missing trunk (install v0.22.2: https://trunkrs.dev/)"; exit 1; }
    @trunk --version
    @if command -v cargo-tauri >/dev/null; then cargo tauri --version; else echo "Optional: cargo-tauri not installed (needed for desktop: cargo install tauri-cli --version '^2' --locked)"; fi
    @if [ "$(uname -s)" = "Linux" ]; then \
        if command -v pkg-config >/dev/null; then \
            for lib in webkit2gtk-4.1 gtk+-3.0 librsvg-2.0; do \
                pkg-config --exists "$lib" || echo "Optional (desktop): missing Linux dev library $lib"; \
            done; \
        else \
            echo "Skipping Linux desktop library checks (pkg-config not installed)"; \
        fi; \
    fi

# Start the Leptos web development server on http://localhost:8080/
dev-web:
    cd apps/web && trunk serve

# Start the Tauri desktop app in development mode
dev-desktop:
    cd apps/desktop && cargo tauri dev

# Build the web frontend bundle (required before tb-desktop checks)
build-web:
    cd apps/web && trunk build --release

# Fast local check (formatting, non-desktop compile, and library unit tests; skips integration tests, doctests, and tb-desktop)
check-changed:
    cargo fmt --all -- --check
    cargo check --workspace --exclude tb-desktop
    cargo test --workspace --exclude tb-desktop --lib

# Full CI-parity check (matches .github/workflows/ci.yml)
check-all: build-web
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy --workspace --exclude tb-tools --exclude tb-ingest --exclude tb-desktop --target wasm32-unknown-unknown -- -D warnings
    cargo test --workspace

# Print a local desktop diagnostic draft without opening a window
triage: build-web
    cargo run --locked -p tb-desktop -- triage --agent

# Offline research CLI for the remaining public helpers. Run from the repository root.
lab *args:
    python3 -m lab {{args}}

# Check remaining public lab helpers and issue routing independently of the app.
# Private ML/training pipelines and their tests live in tactibellum-cloud.
check-lab:
    python3 -m unittest discover -s lab -t .
    node --test .github/scripts/triage.test.cjs
