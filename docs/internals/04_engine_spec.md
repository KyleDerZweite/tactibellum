# Engine behavior and acceptance cases

## First slice — terrain history

Start an empty fight and advance one tick at a time with an ordered sequence of
observed creations, ignitions and removals. Return the tick's ordered events and
the effects active at its end. Allow lookup of any effect seen in this fight.
The caller supplies the interactions. This slice decides neither spread nor damage.

Each creation returns a fresh fight-local identity, even at an occupied position.
Record kind, original side, creation tick and direct source. A source identifies
a unit, battle skill or terrain effect by kind and identity. Pre-existing oil
may have no known source. Keep an unknown source explicit.
Removal records the tick and supplied reason once. The identity remains
resolvable after removal and can never be reassigned within the fight.

Ignition consumes the oil and creates a distinct burning effect. Retain the
oil's identity as its origin and the immediate igniter as its creation source.
The burning effect belongs to the oil's side. Events caused by the new fire
name that fire directly, even when the initial cause was a unit or skill.

### Acceptance cases

- Create and remove a patch in one tick. Observe creation before removal with
  the same identity, an empty active set and a complete lifetime on lookup.
- Create two identical patches. Remove one twice. Observe one removal and
  one survivor. Advance an empty tick. Observe no events and the same survivor.
- Fire A ignites enemy oil B. The resulting fire C ignites oil D, producing E.
  E names C as source and D as origin. C names A and B respectively. C retains
  B's side and E retains D's. Remove A and C. Both links still resolve from E.
- Give a skill and a unit the same numeric ID. Effects from each resolve to
  the correct source kind. Repeat the fight with identical input and compare
  identities, event order and active effects at every tick.

## Next combat checks

- **Targeting.** Use individual positions, footprint edges, facing and target restrictions. Put two equal-distance targets on opposite sides of a firing arc. Only the valid one may be selected. A mirrored setup must mirror the result.
- **Timing.** Record movement, first contact, attack start, projectile release and impact separately. Test a target that dies in flight, a moving target, and two lethal hits at the same instant. Reordering input arrays must preserve the outcome for fixed identities and seed.
- **Terrain.** Check oil placement, ignition and expiry against observed fights. Replay the same seed twice. Every event must resolve its source even if the effect is gone at tick end. Verify damage separately from event history.
- **Settlement.** Derive reactor damage from survivors and round effects. Preserve draws, timeouts and unresolved results. A missing input cannot become a win. Start each replay round from its own checkpoint.

## Later slices

- **State and combat.** Equivalent live and replay deployments yield the same
  versioned observation with unknown IDs preserved. Resolve costs and stats
  from the build catalog. In a stationary duel, verify the lethal hit count
  and time against an independent calculation before and after a tech change.
  Measure outcome agreement separately for duels, formations, crowded movement,
  healing and recorded rounds. Report unsupported cases and draws separately.
- **Prediction.** Compare an investment-share matchup model with a model that
  also sees placement and upgrades. Hold out entire matches, isolate build 2340
  and report calibration and log loss. Changing a future round or fight result
  must leave the current pre-fight prediction unchanged.
- **Search and coaching.** Rank threats by enemy investment and applicable
  matchup evidence. Toggle a required tech and verify the corresponding rule
  switches off or on. Mask unaffordable purchases and illegal placements before
  scoring. Compare each legal edit with holding the board under the same seeds
  and rollout budget. Report cost, expected change and uncertainty. Test a
  learned policy against the same legal choices across multiple rounds.
