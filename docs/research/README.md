# Mechabellum project survey

The December 2026 survey links 40 distinct GitHub repositories. The three reports overlap because some tools address multiple parts of the pipeline. Their rankings reflect usefulness within each category. The shortlist below prioritizes work for Tactibellum. Upstream benchmark figures are self-reported and use different test sets.

- [Replay ingestion, archives and live tracking](replays.md)
- [Simulation, machine learning and recommendations](engines.md)
- [Catalogs, planners, analytics and companion apps](companion.md)

## Integration priorities

| Priority | References | Local experiment and acceptance test |
| --- | --- | --- |
| 1. Historical evidence | [mechcore-replay](https://github.com/qbisi/mechcore-replay), [mechabellum-rs](https://github.com/jtk18/mechabellum-rs) | Import the historical YAML corpus and native 2340 records. Verify contiguous rounds, HP transitions and distinct matches. Keep the two formats separate until deployment reconstruction agrees. |
| 2. Simulation | [mechcore](https://github.com/qbisi/mechcore), [LC1332 simulator](https://github.com/LC1332/mechabellum-simulator) | Combine [versioned engine comparisons](../internals/03_mechcore.md) with focused tests of formation spacing, target switching and attack timing. Resolve disputes against game observations. |
| 3. Outcome model | [LC1332 winrate estimation](https://github.com/LC1332/mechabellum-winrate-estimation), [FogMoe](https://github.com/FogMoe/Mechabellum) | Compare pairwise investment shares with the existing logistic model on matching decision states. Hold out entire matches and tournaments. Check calibration separately from winner accuracy. |
| 4. Legal recommendations | [Guidebellum](https://github.com/JoaoDanielRamos/guidebellum), [Field Guide](https://github.com/JacobSanford/mechabellum-field-guide), [Konter](https://github.com/alex-3015/mechabellum-konter) | Use tech-conditional matchups to propose plays. Verify costs against the local catalog and measure which strong plays the shortlist misses. |
| 5. Player feedback | [MechaCommunityMod](https://github.com/gue88who/MechaCommunityMod), [MechaTracker](https://github.com/charlieprice77/MechaTracker) | Compare useful report fields with read-only log and replay observations. Distinguish observed, inferred and unavailable information in the UI. |

Inspect behavior and record provenance before implementing an idea independently. Keep external repositories out of the build. A license entry describes what the survey found in a particular project. Check code, data and artwork separately before redistributing any of them.
