# Checking a fight in Testing Grounds

Open a 1v1 replay, select **Testing Grounds** and choose a round. Check which side you are viewing before comparing damage.

1. Find the recorded result. This is what happened in the game.
2. On desktop, select **Simulate baseline (detailed)**. The app runs the original deployment locally on a background worker. You can move to another round while it runs. Results from the previous selection are discarded.
3. Read the source under the result. **Replay actions and original seed** means the app verified the round against the file on disk and reconstructed the deployment from its actions. **Reconstructed board** means it used the visible snapshot. Imported files, older builds and unsupported actions can take this path. It can miss experience, movement history, extra equipment, persistent effects and multi-point spells. When the original seed is unavailable, the app uses a fixed seed of 1 for repeatable comparisons.
4. Compare the damage **taken** by each reactor. If red takes 300 and blue takes zero, blue wins. Zero damage on both sides gives no winner from damage alone. A refusal means the engine could not settle the fight.

The detailed run always uses build 2386 rules. Older replays can differ because of balance changes. A single run describes one deployment and seed. It cannot tell you the probability of winning against unknown placements.

## Testing a change

Move a squad or edit a technology. Compare the fast baseline with the fast edited result so both use the same rules. The detailed button keeps using the original board. Only the original round has a recorded outcome. Check supply and deployment limits before trying an edit in a live game.

Web users have the fast comparison. Live and Counter still use the existing forecast model. Running a detailed fight does not train a model, change recommendation order or upload a replay.
