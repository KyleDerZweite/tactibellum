# Simulator

Open **Simulator**, pick a 1v1 replay and select a round. Check which side you control.

- **Run against simulator** compares edited scenarios with the original board using the fast model. Check supply and deployment limits before trying a change in game.
- **Simulate baseline (detailed)** runs the unedited fight locally on desktop. It shows damage taken by each reactor under build 2386 rules. A replay with original actions and seed gives the closest comparison. A reconstructed board may omit effects and uses seed 1 when the original seed is unavailable.

Switching rounds clears the result. A missing deployment or unfinished turn can prevent simulation. Only the original fight has a recorded outcome.

## Coach on desktop

Open **Live** with both armies populated or select a 1v1 replay in **Simulator**. Enter the supply and deployment slots you still have, then choose **Coach**. In Simulator these are extra resources on top of the selected deployment. The scenario editor runs separately.

Compare each row with **Save**. Positive margin means more damage dealt than taken. Check the worst opposing response before spending. A result of 2/2 wins describes two simulated boards. It does not predict a 100% chance to win.

The coach uses build 2386, projected placements and a fixed seed. Confirm XP, loadouts and actual prices in game. Editing the board or changing rounds clears stale results. A timeout can leave fewer comparisons. Missing skill targets or unsupported effects can prevent scoring.
