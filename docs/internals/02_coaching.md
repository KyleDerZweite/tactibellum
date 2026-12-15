# Combat simulation and coaching

The first coaching goal is to answer “What can I do with my remaining supply this round, where should I place it, and when would it fail?” Start with 1v1 on the supported catalog. Give the player a first forecast within one second and refine the recommendation over at most five seconds. These are design targets. The current calculator performs a single synchronous evaluation.

## Current behavior

- [Live board](../../crates/ui/src/live/board_state.rs) spreads unknown positions over the deployment zone. A displayed coordinate can be an estimate. The log does not supply the complete opposing starting board.
- [Live state conversion](../../crates/core/analysis/src/live_calc.rs) preserves levels, bought techs, items and supplied devices. It marks every squad as new, omits orientation and leaves specialist, officer, spell and tower upgrade fields empty. A returning flanker can receive a new deployment delay.
- [Detailed simulation](03_mechcore.md) runs recorded baselines on desktop and scores both archives offline. A settled fight supplies damage for one known board. The surrogate still estimates probabilities for live boards with hidden positions. Before replacing it, compare calibration and latency over multiple plausible enemy placements.
- [Fast combat](../../crates/core/analysis/src/sim.rs) uses a 0.4 second step, a 120 second limit and up to three groups per squad. A timeout and a mutual wipe both have no simulated winner. The calculator skips simulation above 96 squads per side.
- [Forecasting](../../crates/core/analysis/src/surrogate.rs) uses a linear logistic model with 14 features. The [bundled checkpoint](../../data/models/surrogate-baseline.json) records 92 training matches and 720 rounds. Local fitting starts from its weights. Cross-validation trains from a fixed seed to avoid carrying training examples into validation.
- [Counter UI](../../crates/ui/src/counter.rs) shows the heuristic ranking. A purchase delta adds a squad to the current deployment. It does not answer which combination spends the same supply most effectively. [Testing Grounds](../../crates/core/analysis/src/testing_grounds.rs) supports edits to a recorded deployment, including placements and techs.

## Why placement comes first

A local release run at commit `32b48e48` used 127 replay files. The simulator got 710 of 959 decided rounds right across 125 1v1 files. Four simulated draws or timeouts counted as misses. Mean native fight time was 0.48 ms. The model benchmark counted 123 eligible matches and 959 rounds. Its five folds kept matches intact.

| Predictor | Accuracy | Brier | Log loss |
| --- | ---: | ---: | ---: |
| Logistic regression | 74.2% | 0.1903 | 0.5733 |
| MLP 14–8–1 | 74.1% | 0.1870 | 0.5623 |
| Depth-2 boosted trees | 73.8% | 0.1900 | 0.5664 |

The small differences do not establish a model winner. All three use the same features. The simulator produces a categorical result, so comparing calibration requires a separate probability model.

A separate local experiment kept 944 decided rounds with a nonempty opponent roster. It evaluated the first player's bundled forecast twice, replacing only the opponent's positions and marking them unknown on the second pass. It used the live spread formula in replay squad order, inferred the board half from the recorded positions and retained the complete roster and upgrades. Accuracy fell from 701/944 (74.3%) to 617/944 (65.4%). Brier rose from 0.1873 to 0.2278. The predicted winner changed 272 times.

On the same 944 original boards, steps of 0.4, 0.2 and 0.1 seconds yielded 700, 686 and 686 correct winners. Smaller steps alone did not help. This exploratory probe ran outside the workspace. Its masking and step sweep are proposed additions to the evaluation tools. The checkpoint may have seen these matches, and real logs can lack entire squads. Treat the results as sensitivity measurements.

The existing what-if benchmark reported a mean best gain of 14.7 percentage points among three purchases on 944 rounds. It adds a squad to the finished deployment without a supply constraint. Only the original fight was observed. This number cannot establish the value of following the advice.

## Implementation order

Each milestone below is planned. Keep the framework-free decision logic under `crates/core/` and verify native and WASM builds. Keep replay data, training and inference local. Use the [evaluation procedure](../operations/00_development.md#engine-evaluation) between milestones.

### 1. Establish comparable evidence

Freeze a local manifest by build and match. Keep duplicate files, rotations and all rounds of a match in one split. Reserve a later, untouched set of matches for final evaluation. Compare the current simulator, board-only model, calibrated simulator and combined model on identical eligible rounds. Record sample exclusions and uncertainty by match.

Run three separate evaluations with full replay boards, controlled information masking and actual decision-time logs paired with completed replays. In the last case, remove later log batches, fight reports and future upgrades from inputs. Use recorded outcomes only as labels. Track results by round, board size, flank use and position coverage.

**Exit criterion.** A repeatable report explains every denominator, reproduces the baseline and separates prediction accuracy, probability calibration, decision quality and latency.

### 2. Share one decision state

Adapt replay, manual and live inputs to the same decision state. Preserve stable squad identity, facing, placement history, levels, items, bought techs, effects, devices, HP and economy. Track source and observation time per field. Distinguish observed, manually corrected, inferred and unknown values. Keep estimated coordinates separate from confirmed positions. Preserve unknown IDs and flag unsupported effects.

Reconstruct the state before a purchase for coaching. A finished deployment is appropriate for forecasting the recorded fight. Using it as the starting point for a purchase comparison can count the original purchase twice.

**Exit criterion.** The same known state produces the same result through all three adapters with a pinned model. Test an existing flanker, an undo, a manual correction, a changed loadout and missing supply.

### 3. Improve combat fidelity

Keep the existing simulator as a benchmark. Add [paired comparisons with mechcore](03_mechcore.md) and track upstream fixes against game evidence. Prioritize failures observed in controlled fights. Test target acquisition, switching, attack timing, formation spacing and individual casualties first. Then measure movement, blocking, turning, projectile impacts, splash, overkill, shields, tower effects and special abilities. Change one mechanic at a time. Verify values against the game build and document gaps in the catalog.

Capture first contact, target changes, damage, survival, tower loss and end reason in optional traces. Compare against controlled in-game observations where available. Replay outcomes provide winners and reactor damage but cannot establish every intermediate event. Keep remaining army value distinct from reactor damage.

**Exit criterion.** Focused reference fights pass, side swaps and repeated runs are consistent, and held-out results justify the change within the decision budget. Keep a faster approximation only if it preserves strong candidates in search.

### 4. Search legal plays

Use the counter matrix and tech rules to propose candidates. Include alternatives outside the current top five, a no-spend baseline, level-ups, unlocks, purchases, available techs and legal placements. Generate combinations with a shared supply and deployment ledger. Recompute costs after every action. Reject overlaps, unavailable techs and unaffordable sequences. Mark conditional options when a constraint is unknown.

For example, compare two cheap squads with a tech on existing units and with saving the supply. Apply each play to a fresh copy of the same starting state. Score each against the same opponent scenarios. Show total cost, remaining supply, forecast change and downside. Track forecast and resource trade-offs separately until validated preferences exist.

**Exit criterion.** Every recommended sequence can be replayed legally. On small boards compare the shortlist with exhaustive search. Measure how often it retains the best action and how much value is lost. Verify selected comparisons in the game's Testing Grounds to detect simulator bias.

### 5. Model missing enemy information

Start with plausible deployments drawn from compatible replay patterns. Condition on observed squads, known positions, previous rounds, available resources and deployment rules. Preserve confirmed facts across all scenarios. Include asymmetric, defensive, aggressive and flank placements when legal. Learn scenario weights from held-out prediction performance, keeping final test matches untouched.

Estimate the round forecast as the weighted mean of calibrated outcomes across scenarios. Compare each play with no spend within each scenario before aggregating. Show sensitivity to a plausible counterplay. A fraction of wins across hand-picked layouts is a scenario summary until validated against real frequencies.

**Exit criterion.** Beat the single-layout baseline on masked and paired live data. Report Brier score, log loss, calibration by probability band and ranking stability. With fully observed positions the placement sampler should preserve that board.

### 6. Deliver tactical coaching

Run native work off the Tauri UI thread and web work in a Web Worker. Key each request by state revision, build, simulator and model version. Cancel obsolete searches, discard late responses and cache unchanged scenarios. Publish the baseline first, then refine promising plays. At the deadline return the best completed comparison and its coverage. If no comparison completed, label the heuristic fallback explicitly.

Show the action, location, cost, expected effect, supporting combat observation and a failure case. Let the player correct a placement and recalculate. Explain why the ranking changed using trace evidence. Keep unsupported explanations out of the advice.

**Exit criterion.** Measure time from the last relevant input to the visible result on desktop and web, including serialization and rendering. Test rapid edits, slow late rounds, cancellation, keyboard interaction and stale results. Target a first forecast within one second and a p95 refined result within five seconds on stated reference hardware.

### 7. Evaluate longer-term play

Model income, future deployments, unlocks, HP risk and likely opponent replies before optimizing across rounds. Evaluate an imitation policy against the legal search baseline. A value model could estimate future match outcomes from the resulting states. Consider self-play only after controlled tests show that the policy cannot routinely exploit simulator errors. Validate on real decisions outside the training set.

**Exit criterion.** Demonstrate better multi-round decisions against a declared baseline. Keep one-round advice available when strategic evidence is insufficient.

## When to retire the surrogate

Keep the current checkpoint as a comparison during migration. Refit calibration when simulator outputs change. Record the catalog, simulator revision, feature schema and training split with each candidate. Invalidate incompatible cached results. Compare a calibrated simulator with and without the learned board features on the same held-out matches. Retire the combined predictor if the simpler approach preserves calibration, action quality and latency across important slices. A separate fast model may still help shortlist plays if its recall is measured.

Initial research targets are over 85% winner accuracy on complete boards, over 75% on paired live observations and Brier below 0.15 on complete boards. These are aspirations. Report confidence intervals, missing coverage and regressions alongside averages. An accurate winner prediction alone cannot validate a purchase recommendation.
