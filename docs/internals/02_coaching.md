# Coaching

Desktop Live and Simulator share a `Decision` and run the [detailed Mechcore engine](03_mechcore.md) off the UI thread (web has no fight engine): Live runs automatic projected 1v1 simulations with loading and retry, Simulator runs edited and recorded boards sequentially in detail, and Coach compares plays via native runs. Fast Sim, surrogate scoring and UI model fitting are no longer active in the app (legacy CLI tools only).

## Phases 4–6 · Performance, legal actions and recommendations

1. **Observe.** Use two seats, one round, the board, reactor HP, map, remaining supply, slots and available loadouts. Strip player identities, action history and results before IPC. Project missing positions into free grid cells and flag inferred inputs.
2. **Generate.** Always include saving. Check unlock and purchase cost, slots, footprint, towers and round gates. Sample single actions and pairs. Resolve shop levels and prices per seat with the pinned economy, observed officers, equipment and Elite Recruitment. Honor confirmed XP and loadouts. Manual assumptions reset on board changes. Allow movement on arrival, with Deployment Module, Jump Drive or confirmed Redeploy. Check rotated footprints and interceptors. Sample devices, a ready skill or Field Recovery with the supplied refund and an optional replacement.
3. **Shortlist.** Rank changed squads against the opposing mix. Use the [purchase models](../../lab/coach/README.md) to break close calls. Prefer distinct actions before alternate placements. Preserve saving regardless of rank.
4. **Compare.** The desktop search tests up to six plays through 40 squads, four through 60 and two above 60, including Save. Compare the visible board and one inferred response where available. Use identical enemy scenarios for every ranked row. Drop incomplete comparisons. Refused fights never count as losses. Rank by mean reactor damage margin, then worst margin, wins and cost.
5. **Deliver.** Cancel superseded work. Stop after five seconds and report completed comparisons, elapsed time and refusals. Cache up to 128 inputs in process. Win counts across scenarios are descriptive.

## Evaluation

```sh
systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo run --profile sim -p tb-tools -- eval-coach data/corpus/local.jsonl.gz --rounds 1,5,9 --benchmark
```

Use the first available current-build 1v1 deployment for each requested round with 400 extra supply and two slots per seat. `--benchmark` compares a fresh cache with one worker, a fresh cache with up to four workers and an immediate repeat. Each diagnostic run has 120 seconds to complete. A refusal, timeout or different ranked result fails the comparison. The interactive search runs separately with 75 ms reserved for delivery inside the five-second budget. The surrogate score uses all labelled 2386 duels, independent of the search limit.

In one local run, the same 12 fights on rounds 1, 5 and 9 took 5.76, 16.17 and 26.79 seconds serially, 1.53, 4.17 and 6.80 seconds with four workers, and 1–7 ms cached. The adaptive search finished all ten rounds of the sampled round-9 match with a median of 2.31 seconds and no refusals. These are capacity checks on one machine. They do not measure live win rate.

## Phase 7 · Opponent and value models

Run `python3 -m lab evaluate` to compare next purchases, no-purchase activity, placement conditional on unit choice and match value on held-out battles. A successful offline gate alone does not qualify a model for live use.

[Episode export](../../lab/coach/README.md#paired-episodes) provides paired observations and next-deployment labels. Previous deployments are fully revealed in this dataset. Validate on live observations before using it to predict hidden moves.

- Collect paired deployment observations and final boards. Record when information became visible. Keep 2340 separate and split 2386 by battle before creating either perspective. Reserve a fresh event for the final test.
- Predict saving, purchases and placement zones from the visible state. Mask unavailable actions. Compare recall@3 and Brier score against the current purchase prior. Test whether weighting responses improves decisions over equal weights on the same boards.
- Predict eventual match wins from HP, supply, army and unlocks. Compare Brier score, log loss and calibration against HP alone. The [offline experiment](../../lab/coach/README.md) has only eight test battles and loses to HP on Brier score. Keep value out of live ranking until it wins on fresh matches.
- Ship weights only with build and feature versions, reproducible evaluation and a fallback. Offline MLP training experiments on Mechcore board variations are research-only with no deployment.

## Phase 8 · Self-play and reinforcement learning

Run `python3 -m lab verify` for transition coverage. Run `systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 lab/experiments/openings.sh` for a bounded experiment with two training and two held-out battles. The masked policy learns from simultaneous payoff matrices. Swap seats for evaluation and keep results offline. The action sets assume 400 additional supply and two slots on a revealed board.

Use `--self-play` for the one-round 3×3 experiment. It runs 256 best-response updates against empirical frequencies. It cannot measure the value of saving for future rounds.

1. Replay consecutive rounds with recorded actions. Verify supply carry, income, unlocks, XP, HP and terminal outcomes before rolling simulated state forward. Reject unsupported transitions and report coverage.
2. Train a masked policy from demonstrated actions first. Run seeded, simultaneous decisions against frozen opponents with both seats swapped. Each policy sees only its own observations. Reward terminal wins and track illegal actions, refusals and compute cost.
3. Compare against the frozen phase 6 search and phase 7 policy at equal time budgets on held-out openings. Require a positive paired win-rate difference with a 95% confidence interval above zero, no illegal actions and p95 within five seconds. Otherwise keep the experiment offline.

Reserve Testing Grounds for future in-game verification. Independent engine experiments follow the [behavior spec](04_engine_spec.md).
