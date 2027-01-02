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
    cd apps/web && trunk build --release --locked

# Keep the production web client and search crate free of the native Mechcore backend.
# Mirrors the dependency-boundary step in .github/workflows/ci.yml.
check-boundaries:
    #!/usr/bin/env bash
    set -euo pipefail
    runtime_tree="$(cargo tree --locked -p tb-web -p tb-search --edges normal,build --prefix none)"
    if printf '%s\n' "$runtime_tree" | grep '^mechcore-'; then
        echo "Select the native backend at the desktop or CLI entry point." >&2
        exit 1
    fi

# Fast local check (formatting, dependency boundaries, non-desktop compile, and library unit tests; skips integration tests, doctests, and tb-desktop)
check-changed: check-boundaries
    cargo fmt --all -- --check
    cargo check --locked --workspace --exclude tb-desktop
    cargo test --locked --workspace --exclude tb-desktop --lib

# Full CI-parity check (matches the native, web and test jobs in .github/workflows/ci.yml)
check-all: check-boundaries build-web
    cargo fmt --all -- --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo clippy --locked --workspace --exclude tb-tools --exclude tb-ingest --exclude tb-desktop --target wasm32-unknown-unknown -- -D warnings
    cargo test --locked --workspace

# Run the release planner and issue triage script tests (matches the scripts job in ci.yml)
check-scripts:
    python3 -m unittest discover -s .github/scripts -p 'test_*.py'
    node --test .github/scripts/triage.test.cjs

# Print a local desktop diagnostic draft without opening a window
triage: build-web
    cargo run --locked -p tb-desktop -- triage --agent
