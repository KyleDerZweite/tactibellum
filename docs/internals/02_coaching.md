# Coaching

Desktop Live and Simulator share a `Decision` and run the [detailed engine](03_mechcore.md) off the UI thread. The existing Counter and instant estimates retain the fast simulator and surrogate. Local surrogate fitting affects replay analysis only.

## Decision contract

1. **Observe.** Use two seats, one round, the board, reactor HP, map, remaining supply, slots and available loadouts. Strip player identities, action history and results before IPC. Project missing positions into free grid cells and flag inferred inputs.
2. **Generate.** Always include saving. Check unlock and purchase cost, slots, footprint, towers and round gates. Sample single actions and pairs. Replay tech choices and XP-based upgrades are hypothetical. Sales, devices, spells and free repositioning require additional eligibility data.
3. **Shortlist.** Rank changed squads against the opposing mix. Use the [purchase models](../../tools/coach/README.md) to break close calls. Prefer distinct actions before alternate placements. Preserve saving regardless of rank.
4. **Compare.** Evaluate up to six plays against the visible board and one inferred response. Use identical enemy scenarios for every ranked row. Drop incomplete comparisons. Refused fights never count as losses. Rank by mean reactor damage margin, then worst margin, wins and cost.
5. **Deliver.** Cancel superseded work. Stop after five seconds and report completed comparisons, elapsed time and refusals. Cache up to 128 inputs in process. Win counts across scenarios are descriptive.

## Evaluation

```sh
systemd-run --user --scope -p MemoryMax=8G -p MemorySwapMax=0 \
  cargo run --profile sim -p tb-tools -- eval-coach data/corpus/local.jsonl.gz --limit 6 --self-play
```

Score the bundled surrogate on labelled 2386 fights. Stress the first selected boards with 400 additional supply and two slots per side. The optional restricted self-play experiment enumerates up to three actions per seat, then iterates best responses to empirical frequencies for 256 steps. The bounds apply only to that one-round payoff matrix.

Keep the surrogate until paired live observations show comparable calibration, legal-play quality and latency without it. Validate the value model against HP and test multi-round economy transitions before training an RL policy. Reserve Testing Grounds for future in-game verification. Independent engine experiments follow the [behavior spec](04_engine_spec.md).
