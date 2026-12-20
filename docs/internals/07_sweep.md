# Replay and live analysis sweep

## Client behavior

- Local replay analysis reads GRBR directly. Use the [source inventory](06_grbr.md) for wire values and the reconstructed snapshot for analysis. Normalization can discard detail, so tools inspecting a source field should keep the document.
- [TMF projection](tmf.md) selects upload columns and labels explicitly. Source bytes, command bodies and free-form JSON remain local. The offline feature still supports corpus tooling in the public CLI. Keep training and policy experiments in the private cloud repository.
- Desktop Live tracks the board and compares projected counters with the baseline fight. A Mechcore result describes a simulated round. It cannot establish a calibrated probability of winning the match. General coaching is available from Replay → Counters for duels. Browser clients lack the native fight engine.
- The previous Live coaching control, army-value probability and outdated product description were removed. Manual placements now use the same coordinate conversion as simulations.

## Remaining evidence gaps

1. **Tracking.** In a six-round local comparison, all 81 enemy unit and position pairs matched. Only 80 unit and level pairs matched. The test compares multisets, so it cannot establish squad identity across rounds. Capture a minimal anonymous level-change sequence before changing inference. The optional real-log test needs local data and runs separately from CI.
2. **Parser coverage.** The ten committed samples exercise 300 of 417 registered paths. Add anonymized cases for the remaining paths, especially nested snapshots. Build 2340 and 2367 each have one checked-in example. Keep undocumented numeric values available until their meaning is confirmed.
3. **Counter quality.** Compare against recorded outcomes by build and mode in the private evaluation pipeline. Measure changes against saving supply and report unsupported mechanics separately. Keep historical 2340 results separate. The current smoke test cannot establish ranking quality.
4. **Repository boundary.** Public offline helpers and artifact export still support local development and release checks. Verify private consumer compatibility with the upload schema and identity version before deployment. No cloud deployment or new release is part of this change.
