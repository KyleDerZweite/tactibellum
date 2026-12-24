# Development

Local setup, development servers, quality gates, self-hosting, and replay fixtures.

## Prerequisites

- **Rust:** Install via [rustup](https://rustup.rs/). The pinned toolchain (`1.100.0`), `rustfmt`, `clippy`, and `wasm32-unknown-unknown` target are configured in [rust-toolchain.toml](../../rust-toolchain.toml).
- **Trunk:** Install [Trunk](https://trunkrs.dev/) (CI uses `v0.22.2`).
- **just:** Optional task runner for the [justfile](../../justfile) recipes (`cargo install just` or system package).
- **Desktop (Linux):** Install Tauri 2 CLI (`cargo install tauri-cli --version '^2' --locked`) and system dev packages (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `librsvg2-dev` on Debian/Ubuntu).
- **Desktop (Windows):** Not released yet. WebView2 is preinstalled on Windows 10 and 11. See the [Windows support plan](02_windows-release.md) for the remaining slices.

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

Pass the public origin to add the [tech guide](#tech-guide) under `/guide/`. Without it the image contains the app only.

```sh
docker build --build-arg GUIDE_BASE_URL=https://example.org -t tactibellum .
```

## Tech guide

`tb-guide-site` writes one static HTML page per unit, an index, `guide/sitemap.xml` and `robots.txt`. The pages need no JavaScript.

```sh
just build-guide https://example.org
# or: cargo run --locked -p tb-guide-site -- --base-url https://example.org --out target/guide-site
```

- `--base-url` is required. Canonical links, Open Graph tags and the sitemap use it. It is the URL the output directory is served from.
- The generator replaces `guide/` and `robots.txt` in the output directory and keeps other files. It refuses to replace a `guide/` folder it did not write.
- Links between pages are relative. "Open the app" points to the directory above `guide/`.
- Search engines read `robots.txt` only at the root of a host. If you serve the site below a path, submit the sitemap yourself.
- `tb-desktop` embeds `apps/web/dist`. Write the guide elsewhere for local previews. The Docker build writes it there because that image contains only the web client.

Serve a local preview, then open <http://localhost:8000/guide/>:

```sh
python3 -m http.server --bind 127.0.0.1 --directory target/guide-site
```

Page content comes from `GuideReport` in `tb-analysis`. To add advice, edit [tech-notes.json](../../data/wiki/tech-notes.json) or the [counter matrix](../../data/counters/matrix.json), not the generator. The build stamp comes from the bundled catalog.

## Replays and fixtures

The reader supports historical build `2340` and game builds `2367`, `2379` (`2.1.0.2.2379`), `2386` (same format) and [`2409`](../internals/06_grbr.md) and rejects replays from other builds. It accepts `BattleRecord` XML and native binary wrappers up to 8 MiB, rejecting DTDs and entity declarations. Names and costs come from the bundled `2.2.0.0.2409` catalog for every build.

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
run_eval eval-latency --squads 40,60 --iters 3
printf 'Results in %s\n' "$results"
```

These commands use a Linux user systemd session. Use an equivalent memory limit on other hosts. Run one job at a time. Record the hardware, build profile, commit, catalog and replay selection with the results.

| Command | What it measures | Interpretation |
| --- | --- | --- |
| [`eval-coach`](../internals/02_coaching.md#evaluation) | Search latency, paired comparisons and optional one-round self-play | Additional supply is hypothetical. Report refusals and timeouts with timing. |
| `eval-latency` | One projected Mechcore duel and a full Coach search on synthetic 40 and 60 squad boards | Boards come from the bundled catalog, not a replay. Report cold, warm and timeout counts separately. |

The legacy fast simulator, surrogate training, `eval-sim`, `eval-whatifs` and `eval-perf` commands were removed with `crates/combat/fast`. Live Insights uses local ONNX inference via `tb-surrogate` (ABI v1) when a compatible model is loaded and falls back to the transparent army-value comparison otherwise.

### Evidence for engine changes

1. Freeze the same input files and order for both revisions. Check for duplicate matches across splits. Report build coverage, rejected files, draws, missing states and eligible rounds per tool.
2. Compare individual outcomes on matched rounds. For uncertainty estimates resample whole matches. Keep final test matches out of feature selection and calibration.
3. For a placement test, hold the roster and upgrades fixed, mask enemy positions and compare against known positions. For a live test, replay the log only up to the decision time. Report those as separate experiments.
4. For recommendations, compare legal alternatives from the same pre-purchase state and supply. Record actual outcomes from controlled game trials where available. Report disagreement with simulation and cases where the preferred play changes across opposing layouts.
5. For latency, measure first forecast and final recommendation separately, including the slowest board sizes and cancelled requests. Report median and p95 on native and WASM clients.

For external comparisons, follow the [mechcore revision and regression procedure](../internals/03_mechcore.md#following-upstream-fixes).

Position masking, paired log evaluation, search quality and end-to-end coaching latency still require separate experiments.

## Import historical tournaments

Use the pinned tournament archive for offline analysis. The CLI reads its GitHub tarball directly, without extracting thousands of files. Run from the repository root on Linux with a user systemd session.

```bash
set -e
umask 077
revision=2b38fc5bf80a2fc5e98d5d5db18d4be7fdc0359d
dir="$HOME/.local/share/tactibellum/research/mechcore-replay/$revision"
mkdir -p "$dir"
test -f "$dir/salt" || head -c 32 /dev/urandom > "$dir/salt"
curl -fL "https://codeload.github.com/qbisi/mechcore-replay/tar.gz/$revision" -o "$dir/corpus.tar.gz"
cargo build --release -p tb-tools >"$dir/build.log" 2>&1
systemd-run --user --scope -p MemoryMax=2G -p MemorySwapMax=0 \
    target/release/tb-tools import-tournaments "$dir/corpus.tar.gz" \
    --salt-file "$dir/salt" --out "$dir/rounds.jsonl"
wc -l "$dir/rounds.jsonl"
```

Keep the salt private and reuse it to join exports. Choose an unused output path. The importer validates one match at a time and publishes the completed file without overwriting existing files. It rejects duplicate battle identifiers, unsupported builds, discontinuous rounds, missing final results, documents over 2 MiB and archives reaching 512 MiB expanded. Use trusted archive snapshots. The included [small synthetic example](../../fixtures/tournament-2340.yaml) exercises the format without player data.

### Round JSONL schema 1

Each line is one JSON object. Group by `battle` and order by `round`. Side arrays always use blue first and red second.

| Fields | Meaning |
| --- | --- |
| `schema`, `build`, `event`, `battle`, `map_id`, `round` | Schema version, original build, date and region folder, salted battle pseudonym, map and one-based round. Player headers are omitted. |
| `hp`, `supply`, `sell_supply` | Starting reactor HP, recorded supply and sum of unit resale values per side. Resale value is a rough baseline for comparison. |
| `units`, `context` | Starting squads in source coordinates, officers, unlocked units, researched techs, tower levels, blueprints, skills, equipment, constructions and devices. |
| `opening`, `reinforce_offers`, `actions` | Round-zero choices attached to round one, reinforcement offers when present, then each side's ordered decisions for this round. |
| `simulator_build`, `layout` | Target balance build and projected combat input after applying actions. A missing layout cannot be simulated. |
| `next_hp` | Reactor HP from the next checkpoint or the final result. Reserve for labels and exclude it from forecast inputs. |

The pinned archive contains 2,562 matches and 20,275 played rounds. A one-sided HP decrease yields 20,142 proxy labels. The other 133 rounds are retained but excluded from scoring. Predicting the side with higher starting resale value scores 50.52% with half credit for ties. This measures a pre-deployment signal. The separate layout contains the upgraded combat board. Historical outcomes stay outside current surrogate training. The synthetic dataset uses fresh 2386 simulations of projected tournament layouts. Keep all rounds from a match in the same split.

Native 2340 BattleRecord files follow the ordinary replay path. They retain their recorded version and use the newer catalog for lookup. Legacy surrogate training and the removed fast-simulator commands excluded historical 2340 records. For a separate WASM compatibility check run `cargo check -p tb-grbr --features tournament --target wasm32-unknown-unknown`.

## Score the published round archives

The published archives hold layouts for simulator build 2386. The evaluator rejects them at the current 2409 pin. To reproduce the published scores, check out `da77ea36`, the last commit with the 2386 engine. Scoring them under 2409 needs a new export from the original sources.

Build the native CLI with the throughput profile. Cargo fetches the pinned mechcore revision on the first build. Run one bounded evaluation at a time. Each command creates a new predictions file and writes aggregate JSON to stdout.

```sh
cargo build --locked --profile sim -p tb-tools
run_dir=$(mktemp -d "$HOME/tactibellum-run.XXXXXX")
for corpus in local tournaments-2340; do
    systemd-run --user --scope -p MemoryMax=3G -p MemorySwapMax=0 \
        target/sim/tb-tools eval-corpus "data/corpus/$corpus.jsonl.gz" \
        --workers 4 --out "$run_dir/$corpus.scores.jsonl" > "$run_dir/$corpus.json"
done
```

The evaluator accepts 1 to 16 workers. It processes up to 128 rounds per batch in input order. Discard partial output if a run fails. Compare the [source builds and denominators](../../data/corpus/README.md) before interpreting scores. To compress an uncompressed import, use `gzip -n -c rounds.jsonl > tournaments.jsonl.gz`.

### Export your own local corpus

```sh
umask 077
export_dir=$(mktemp -d "$HOME/tactibellum-export.XXXXXX")
head -c 32 /dev/urandom > "$export_dir/salt"
systemd-run --user --scope -p MemoryMax=3G -p MemorySwapMax=0 \
    target/sim/tb-tools export-rounds "$REPLAY_DIR" \
    --out "$export_dir/local.jsonl.gz" --salt-file "$export_dir/salt"
```

Set `REPLAY_DIR` to a directory of native replay files. The exporter reads direct children, deduplicates battles and reports skipped files. Keep the salt and raw sources private. Compare the export against the original identities before sharing any dataset. A replay can still be recognized by its deployment sequence. The app never publishes an export.

### Recovering from a simulator regression

The replay viewer remains available when a detailed run fails. Keep the failing row and its recorded label together. Use the previous known-good engine revision in both dependencies in `crates/combat/mechcore/Cargo.toml`, refresh the lockfile and rebuild. Run `cargo test -p tb-combat`, which includes a fixed fight and the projection regression rounds, and compare the same archives before distributing another desktop build. If the target game version changed, regenerate layouts from the original private sources. The evaluator rejects mismatched simulator versions. This rollback procedure has not been exercised on an installed release.

## Offline Mechcore surrogate experiments

Backend services, ML training, dataset packing, surrogate/policy experiments and the separate website live in the private `tactibellum-cloud` repository (see [docs/README.md](../README.md) and [boundaries](../internals/05_boundaries.md)). The public client repo keeps only the shared Rust tools (`generate_boards`, `expand_boards`, `label_proposals`) and the checked-in runtime models under `models/`. Run private ML jobs from `tactibellum-cloud` with bounded memory and keep checkpoints, anonymous corpora and results out of Git; historical [Board V2 pilot results](../internals/board-v2.md) remain for context.

## Release boundaries

Desktop and browser builds must consume only the committed runtime models. See [reference fixture generation](../internals/05_boundaries.md#replay-and-reference-formats) for bounded engine comparisons.

Keep LICENSE, LICENSE-lucide and NOTICES.md in the built frontend. Preserve the art and font notices.
