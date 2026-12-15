# Coaching

The goal is to recommend a legal play, its placement and its downside within five seconds. Aim for a first estimate within one second. A replay with a known board and seed measures combat fidelity. Live estimates also depend on hidden placements and purchases.

## Current behavior

Live and Counter rank counters heuristically and estimate individual purchase deltas with the bundled surrogate. Local fitting affects replay analysis only. The [Simulator](../simulator.md) compares edits locally. Desktop also runs detailed baselines.

## Implementation order

1. **Evidence.** Split by match, build and event. Compare winner, reactor damage, refusals and latency on the same rounds. Reserve fresh games for validation.
2. **State.** Share one decision snapshot across live, replay and search. Preserve observed placements and mark inferred fields. Exclude future actions and outcomes.
3. **Combat.** Implement the [engine spec](04_engine_spec.md) in small independent slices. Compare against recorded results and the detailed baseline.
4. **Search.** Include saving supply. Reject unaffordable or overlapping plays. Compare shortlists with exhaustive search on small boards.
5. **Uncertainty.** Test each play against the same plausible enemy boards. Validate scenario weights on paired live observations.
6. **Delivery.** Cancel stale work on board edits. Return the best completed comparison by the deadline, with cost, location and a failure case.
7. **Strategy.** Validate multi-round search against real decisions before using self-play.

## Testing Grounds

Reserve this desktop tab for future in-game automation. A suite should load a controlled scenario, run the fight in the game and capture the outcome with its build and seed. Stop on an unexpected game state. Keep local simulation in Simulator.

## When to retire the surrogate

Compare calibrated simulation alone with the combined model on held-out live positions. Require comparable Brier score, log loss, legal-play quality and p95 latency. Retain the fast shortlist if it saves time without losing strong candidates.
