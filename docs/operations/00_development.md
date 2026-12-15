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

## Engine evaluation

Use the [coaching roadmap](../internals/02_coaching.md) to choose the question and the appropriate baseline. Run the following from the workspace root. The fixture directory is a smoke test. Use a small, fixed, build-compatible local corpus for comparisons. Keep inputs, logs and checkpoints outside Git.

```bash
set -e
replays=fixtures/replays
results=$(mktemp -d "$HOME/tactibellum-eval.XXXXXX")
cargo build --release -p tb-tools >"$results/build.log" 2>&1
tool=target/release/tb-tools
run_eval() {
    systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 "$tool" "$@"
}
run_eval eval-sim "$replays" >"$results/sim.txt"
run_eval train-surrogate "$replays" --benchmark >"$results/models.txt"
run_eval eval-whatifs "$replays" >"$results/whatifs.txt"
run_eval eval-perf --replay-dir "$replays" --corpus-size 4 --iters 5 --out "$results/perf.json"
printf 'Results in %s\n' "$results"
```

These commands use a Linux user systemd session. Use an equivalent memory limit on other hosts. Run one job at a time. Limit the input directory itself because the performance benchmark reads files before resizing its corpus. Increase the corpus size for representative workloads and record the hardware, build profile, commit, catalog, checkpoint and replay selection with the results.

| Command | What it measures | Interpretation |
| --- | --- | --- |
| `eval-sim` | Decided 1v1 winners and native fight timing | Simulated draws and timeouts count as misses. The mean and slowest fight exclude UI and search. |
| `train-surrogate --benchmark` | Logistic, MLP and boosted trees on up to five match-grouped folds | Requires two eligible matches. Compare held-out Brier and log loss alongside accuracy. Training Brier helps identify overfitting. |
| `eval-whatifs` | First player's best predicted gain among up to three heuristic purchases | The original winner is observed. Alternative outcomes are predictions. Report the eligible count separately. |
| `eval-perf` | Timed app operations on a resized replay corpus | Repeating files simulates workload size. It adds no independent training examples. |

Keep `--benchmark` for read-only model comparisons. Omitting it trains a checkpoint and defaults to replacing the bundled model. For an isolated training run use `run_eval train-surrogate "$replays" --out "$results/candidate.json"`. Inspect the catalog and schema before considering a replacement.

### Evidence for engine changes

1. Freeze the same input files and order for both revisions. Check for duplicate matches across splits. Report build coverage, rejected files, draws, missing states and eligible rounds per tool.
2. Compare individual outcomes on matched rounds. For uncertainty estimates resample whole matches. Keep final test matches out of feature selection and calibration.
3. For a placement test, hold the roster and upgrades fixed, mask enemy positions and compare against known positions. For a live test, replay the log only up to the decision time. Report those as separate experiments.
4. For recommendations, compare legal alternatives from the same pre-purchase state and supply. Record actual outcomes from controlled game trials where available. Report disagreement with simulation and cases where the preferred play changes across opposing layouts.
5. For latency, measure first forecast and final recommendation separately, including the slowest board sizes and cancelled requests. Report median and p95 on native and WASM clients.

For external comparisons, follow the [mechcore revision and regression procedure](../internals/03_mechcore.md#following-upstream-fixes).

The current CLI covers the four rows above. Position masking, paired log evaluation, search quality and end-to-end coaching latency still require separate experiments.
