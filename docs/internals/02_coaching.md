# Coaching

Live tracks the observed match and supports counter analysis. Selecting a counter starts placement on the editable board. Save a baseline before placement to compare the change in reactor damage margin. The baseline resets when the battle, round or side changes. Confirming placement updates the projected 1v1 [Mechcore duel](03_mechcore.md). The result describes that board and its assumptions. Missing positions are estimated. Opening supply is displayed separately when remaining supply is unknown.

Desktop Replay → Counters compares additional plays on the recorded deployment. Supply and slots are editable assumptions. The comparison can use the deployed opposing board, so it is a retrospective what-if analysis. The native request strips recorded outcomes, player keys and action history. Changing rounds invalidates and cancels previous work.

Live Insights can display an ONNX round estimate from `tb-surrogate` (currently ABI v1) for the projected board. Model accuracy describes a dataset. It provides no guarantee about one fight. Without a compatible model, the panel compares army values. No whole-match probability is inferred from either signal. Updating `tb-surrogate` to `D=48` + `vocab.json` is an open follow-up paired with the `tactibellum-cloud` model contract.

## Phases 4–6 · Performance, legal actions and recommendations

1. **Observe.** Use two seats, one round, the board, reactor HP, map, remaining supply, slots and available loadouts. Strip player identities, action history and results before IPC. Project missing positions into free grid cells and flag inferred inputs.
2. **Generate.** Always include saving. Check unlock and purchase cost, slots, footprint, towers and round gates. Sample single actions and pairs. Resolve shop levels and prices per seat with the pinned economy, observed officers, equipment and Elite Recruitment. Honor confirmed XP and loadouts. Manual assumptions reset on board changes. Allow movement on arrival, with Deployment Module, Jump Drive or confirmed Redeploy. Check rotated footprints and interceptors. Sample devices, a ready skill or Field Recovery with the supplied refund and an optional replacement.
3. **Shortlist.** Rank changed squads against the opposing mix. Use the [purchase models](../../models/purchase/v1/) to break close calls. Prefer distinct actions before alternate placements. Preserve saving regardless of rank.
4. **Compare.** The desktop search tests up to six plays through 40 squads, four through 60 and two above 60, including Save. Compare the visible board and one inferred response where available. Use identical enemy scenarios for every ranked row. Drop incomplete comparisons. Refused fights never count as losses. Rank by mean reactor damage margin, then worst margin, wins and cost.
5. **Deliver.** Cancel superseded work. Stop after 30 seconds and report completed comparisons, elapsed time and refusals. Cache up to 128 inputs in process. Win counts across scenarios are descriptive.

## Evaluation

ML training, surrogate/encoder models, policies, cross-validation, rollout gates, transitions and self-play experiments live in the private `tactibellum-cloud` repository (see [boundaries](05_boundaries.md)). This public repo keeps only the checked-in runtime models under `models/`.

```sh
systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo run --profile sim -p tb-tools -- eval-coach data/corpus/local.jsonl.gz --rounds 1,5,9 --benchmark
```

Use the first available current-build 1v1 deployment for each requested round with 400 extra supply and two slots per seat. `--benchmark` compares a fresh cache with one worker, a fresh cache with up to four workers and an immediate repeat. Each diagnostic run has 120 seconds to complete. A refusal, timeout or different ranked result fails the comparison. The interactive search runs separately with 75 ms reserved for delivery inside the replay search budget.

In one local run, the same 12 fights on rounds 1, 5 and 9 took 5.76, 16.17 and 26.79 seconds serially, 1.53, 4.17 and 6.80 seconds with four workers, and 1–7 ms cached. The adaptive search finished all ten rounds of the sampled round-9 match with a median of 2.31 seconds and no refusals. These are capacity checks on one machine. They do not measure live win rate.

`eval-latency` measures the two surfaces directly on synthetic large boards:

```sh
systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo run --release -p tb-tools -- eval-latency --squads 40,60 --iters 3
```

It builds a deterministic 20v20 and 30v30 board from the bundled catalog (round 8, levels 1 to 3, 600 supply and three slots per seat) and times one projected Mechcore duel plus a full Coach search per iteration. The Coach uses a fresh cache for the cold rows and a primed shared cache for the warm rows, mirroring the desktop process cache. One local run on an 8-core Ryzen 7 7840HS with 16 threads, release build and the working tree on top of `ce073c50`:

| Squads per board | Live median | Live p95 | Coach cold median | Coach cold p95 | Coach warm median | Coach warm p95 | Timeouts |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 40 (20v20) | 943 ms | 955 ms | 3051 ms | 3051 ms | 94 ms | 95 ms | 0 |
| 60 (30v30) | 1476 ms | 1481 ms | 3267 ms | 3318 ms | 198 ms | 199 ms | 0 |

The shortlist drops from six candidates through 40 squads to four through 60, so the larger board costs slightly more even with fewer fights. Both surfaces stay inside the five-second Coach budget. The measurement excludes IPC, queueing behind an earlier request and first render. Warm rows only cover repeated decisions on an unchanged board.

## Reasoning output

Every recommendation should answer four questions in the panel:

1. What changes? The play label, supply cost and the squads or action it adds.
2. Why does it rank here? Average and worst margin, wins across paired scenarios, and the gain over saving.
3. What does the opponent do about it? The named worst opposing response from the paired scenarios.
4. How does it fit the draft and the visible pattern? The drafted specialist, the dominant composition tags and the counter that answers them.

The current panel covers the first three. The first row is marked **Top pick**. A matchup note comes from the bundled counter matrix for the added unit against its strongest opposing answer. The worst opposing response is the scenario with the lowest margin, including its reactor damage and whether it is the baseline or an inferred purchase. Rows carry an **Inferred board** or **Timed out** flag when the inputs or the search are incomplete.

Rules for new reasoning text:

- Derive every sentence from simulated rows, the catalog or the counter matrix. Never invent a cause for a margin.
- Name inferred inputs and sample counts. A pattern without evidence stays out of the panel.
- Keep notes short and free of raw IDs.
- Compute text after the timed search. It must not change the five-second budget or the ranking.
- The baseline response is shown as `current board` so a row without an inferred purchase is still readable.

Next slices:

1. **Pattern signals.** Tag the visible composition from catalog roles and stats (chaff, air, splash, single target, range) and show the dominant tag with the candidate that answers it. Reuse the counter matrix instead of a new model.
2. **Specialist direction.** Map each drafted specialist to the economy or combat direction the shop already prices. Show one line that connects that direction to the recommended play, with tests for every catalog specialist and a name-only fallback for unknown IDs.
3. **Local pattern evidence.** Aggregate recurring responses from local replays on device and show counts with a minimum sample. Keep the result out of live ranking until it beats the recorded baseline, per the calibration gate below.
4. **Explanation tests.** Snapshot the notes for fixed boards, and assert that every purchase row names a matchup and a worst opposing response.

## Purchase model

The [bundled weights](../../models/purchase/v1/) hold one logistic model per unit: how likely a player buys it, given the round, HP difference, both armies and unlocks. They come from 83 local 1v1 matches of builds 2386 and 2409 (1,074 round transitions). Both seats use the same table.

Five-fold cross-validation by match on the 15 matches of build 2409 (209 transitions):

| Trained on | Top-1 | Recall@3 | Recall@5 | MRR | Brier |
| --- | ---: | ---: | ---: | ---: | ---: |
| 2386 only (previous weights) | 0.292 | 0.410 | 0.551 | 0.486 | 0.0450 |
| 2409 only | 0.359 | 0.430 | 0.558 | 0.528 | 0.0444 |
| 2386 and 2409 (bundled) | 0.340 | 0.436 | 0.581 | 0.520 | 0.0441 |
| Purchase frequency alone | 0.330 | 0.328 | 0.455 | 0.475 | 0.0473 |

The sample is small, so differences between the first three rows are weak evidence. The model only breaks close calls in the shortlist. Retrain it when more 2409 matches are available.

## Phase 7 · Opponent and value models

In `tactibellum-cloud`, compare next purchases, no-purchase activity, placement conditional on unit choice and match value on held-out battles. A successful offline gate alone does not qualify a model for live use.

The paired episode export in `tactibellum-cloud` provides paired observations and next-deployment labels. Previous deployments are fully revealed in this dataset. Validate on live observations before using it to predict hidden moves.

- Collect paired deployment observations and final boards. Record when information became visible. Keep deprecated builds separate and split 2409 by battle before creating either perspective. Reserve a fresh event for the final test.
- Predict saving, purchases and placement zones from the visible state. Mask unavailable actions. Compare recall@3 and Brier score against the current purchase prior. Test whether weighting responses improves decisions over equal weights on the same boards.
- Predict eventual match wins from HP, supply, army and unlocks. Compare Brier score, log loss and calibration against HP alone. The offline experiment has only eight test battles and loses to HP on Brier score. Keep value out of live ranking until it wins on fresh matches.
- Ship weights only with build and feature versions, reproducible evaluation and a fallback. Offline MLP training experiments on Mechcore board variations are research-only with no deployment.

## Phase 8 · Self-play and reinforcement learning

Transition verification, the masked single-round self-play experiment and reward-training pipelines live in `tactibellum-cloud`. Keep their experiments offline until they pass the gates below; the public client repo does not carry training or self-play code.

The self-play experiment learns from simultaneous payoff matrices with two training and two held-out battles. Swap seats for evaluation and keep results offline. The action sets assume 400 additional supply and two slots on a revealed board.

Use `--self-play` for the one-round 3×3 experiment. It runs 256 best-response updates against empirical frequencies. It cannot measure the value of saving for future rounds.

1. Replay consecutive rounds with recorded actions. Verify supply carry, income, unlocks, XP, HP and terminal outcomes before rolling simulated state forward. Reject unsupported transitions and report coverage.
2. Train a masked policy from demonstrated actions first. Run seeded, simultaneous decisions against frozen opponents with both seats swapped. Each policy sees only its own observations. Reward terminal wins and track illegal actions, refusals and compute cost.
3. Compare against the frozen phase 6 search and phase 7 policy at equal time budgets on held-out openings. Require a positive paired win-rate difference with a 95% confidence interval above zero, no illegal actions and p95 within five seconds. Otherwise keep the experiment offline.

Reserve Testing Grounds for future in-game verification. Track shared engine fixes [upstream](03_mechcore.md).
