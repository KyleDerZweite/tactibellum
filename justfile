set shell := ["bash", "-euo", "pipefail", "-c"]

# List available recipes
default:
    @just --list

# Check required local tools and versions
setup:
    @echo "Checking required tools..."
    @rustup show active-toolchain
    @command -v trunk >/dev/null || { echo "Missing trunk (install v0.22.2: https://trunkrs.dev/)"; exit 1; }
    @trunk --version
    @if command -v cargo-tauri >/dev/null; then cargo tauri --version; else echo "Optional: cargo-tauri not installed (needed for desktop: cargo install tauri-cli --version '^2' --locked)"; fi

# Start the Leptos web development server on http://localhost:8080/
dev-web:
    cd apps/web && trunk serve

# Start the Tauri desktop app in development mode
dev-desktop:
    cd apps/desktop && cargo tauri dev

# Build the web frontend bundle (required before tb-desktop checks)
build-web:
    cd apps/web && trunk build --release

# Fast local check (formatting + workspace compile + library unit tests)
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
