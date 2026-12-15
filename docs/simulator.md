# Simulator

Open **Simulator** and select a round and side. It uses the active replay or opens the most recently modified available 1v1 file. **Replay** takes you back to the same match from any tab.

- **Desktop** reads your game folder automatically. Check Settings if the list is empty.
- **Web** imports a `.grbr` once for Dashboard, Replay, Analytics and Simulator board inspection, with no fight engine. The file stays in this browser’s IndexedDB for this site, including names and IDs. Reimporting identical bytes keeps one copy. Clear site data to remove stored files and settings. There is no account sync. If storage is unavailable, imported matches last for the session.

- **Detailed simulation (desktop):** Powered by Mechcore under build 2386 rules. **Simulator** runs edited and recorded boards sequentially in detail, showing reactor damage taken by each side. A replay with original actions and seed gives the closest comparison; a reconstructed board may omit effects and uses seed 1 when the original seed is unavailable. **Live** automatically runs projected 1v1 simulations with loading and retry states. Fast Sim, surrogate scoring, and UI model fitting are no longer active in the app.

Switching rounds clears the result. A missing deployment or unfinished turn can prevent simulation. Only the original fight has a recorded outcome.

## Coach on desktop

Open **Live** with both armies populated or select a 1v1 replay in **Simulator**. Enter the supply and deployment slots you still have, then choose **Coach** to rank plays via native Mechcore comparisons. In Simulator these are extra resources on top of the selected deployment. The scenario editor runs separately.

Compare each row with **Save**. The average and worst changes compare the same enemy responses against saving. The first row is the top pick. A matchup note comes from the counter guide, and the worst opposing response names the scenario that hurt that play most. Positive margin means more damage dealt than taken. Check the worst opposing response before spending. A result of 2/2 wins describes two simulated boards. It does not predict a 100% chance to win.

Under **Available actions**, enter remaining unlocks, select a ready skill and mark squads with full XP. For Field Recovery, select a target and enter the refund shown in game. The coach can spend that refund on a replacement. **Allow hypothetical XP and unknown replay techs** opens extra what-ifs. Leave it off for ordinary play.

Zero slots stops unit purchases. Devices, skills and moves can still be available. The coach checks new squads, Deployment Module, Jump Drive and confirmed Redeploy. Coordinates use the board center as the origin.

The coach uses build 2386, projected placements and a fixed seed. Large boards get a smaller shortlist. Check missing modifiers, cooldowns and projected targets in game. Editing the board or changing rounds clears stale results. A timeout can leave fewer comparisons. Missing skill targets or unsupported effects can prevent scoring.
