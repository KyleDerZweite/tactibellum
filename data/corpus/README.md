# Round archive v1

The two gzip streams contain 2,689 matches and 21,266 rounds. Read them one JSON object per line. Each fight has its own starting state, so a failed prediction never changes a later deployment. To verify the downloads, run `sha256sum -c SHA256SUMS` from this directory.

| Archive | Source | Matches | Rows |
| --- | --- | ---: | ---: |
| [tournaments-2340.jsonl.gz](tournaments-2340.jsonl.gz) | [mechcore-replay at 2b38fc5b](https://github.com/qbisi/mechcore-replay/tree/2b38fc5bf80a2fc5e98d5d5db18d4be7fdc0359d/tournaments), 18 event folders | 2,562 | 20,275 |
| [local.jsonl.gz](local.jsonl.gz) | Maintainer's replay collection, builds 2379 and 2386 | 127 | 991 |

## Read a round

```python
import gzip
import json

with gzip.open("local.jsonl.gz", "rt", encoding="utf-8") as rows:
    for line in rows:
        row = json.loads(line)
        if row["projection"] == "replay":
            print(row["build"], row["round"], row["layout"]["blue"]["units"])
            break
```

- Join on `(battle, round)`. Keep whole matches in the same train/test split. Hold out entire events when evaluating tournament transfer.
- `build` records the game version. `simulator_build` records the rules for the combat-ready `layout`. Every published layout targets 2386. Coordinates inside a layout are side-local. Rotate red by 180 degrees for world coordinates.
- [Tournament fields](../../docs/operations/00_development.md#round-jsonl-schema-1) include original decisions and pre-deployment units. The layout uses upgraded prices and rules. Only a one-sided reactor decrease supplies a winner label.
- Local rows store a `snapshot` with match-local seats. In 1v1, seat 0 is blue and seat 1 is red. `projection` distinguishes current replay actions, compatible 2379 actions (`cross_build`), reconstructed snapshots, concessions, incomplete turns, missing layouts and unsupported modes. Fifteen 2379 rounds have no recorded opposing army (`missing_army`). Their original observations remain available, including two equipment IDs absent from the newer catalog.
- Exclude `next_hp` and `snapshot.outcome` from model inputs. A post-purchase layout also reveals the opposing decisions. Using that board to rank earlier purchases would leak future information.

## Privacy and provenance

The export replaces battle IDs with keyed pseudonyms and player IDs with match-local seat numbers. It omits player names, user IDs, ratings, raw paths and local dates. The source salt is private. Gameplay IDs, random seeds, placements and tournament event folders remain for reproduction. Someone with the original replay can still match a distinctive game. Treat the data as pseudonymized.

The source code license does not grant rights to the underlying game or third-party replay collection. See the [upstream collection notes](https://github.com/qbisi/mechcore-replay/blob/2b38fc5bf80a2fc5e98d5d5db18d4be7fdc0359d/README.md) and [evaluation commands](../../docs/operations/00_development.md#score-the-published-round-archives).

## Paired results

After [running both evaluations](../../docs/operations/00_development.md#score-the-published-round-archives), run `python3 data/corpus/report.py "$run_dir"` with Python 3.10 or later. The script checks row alignment, reports each build and projection separately, and excludes unlabelled and unsettled fights from paired accuracy. Missing count keys mean zero. Divide absolute error by twice the number of damage pairs for mean absolute error per reactor.

The fast column in the paired comparison uses the experimental edge-distance and sub-tick rules. On the 20,142 historical labels it got 13,834 right compared with 13,627 under the original rules. On the 959 decided local replay snapshots the same change went from 710 to 705 correct. The live model retains its original simulation features. Neither dataset is an untouched validation set.

### Local results

| Source | Rows | Settled | Correct winner | Exact damage on both reactors |
| --- | ---: | ---: | ---: | ---: |
| 2386 replay actions | 432 | 429 | 427 / 427 | 375 / 375 |
| 2379 under 2386 rules | 559 | 525 | 516 / 516 | 458 / 459 |

The remaining 2386 rows are two concessions and one incomplete deployment. The 2379 collection has 19 free-for-all rounds and 15 with no opposing army. A settled fight can lack a recorded winner or complete damage observations. A perfect result on observed 2386 fights measures replay fidelity given both deployments, actions and the seed. It cannot establish live forecast accuracy, performance on other maps or superiority over the library used to simulate those fights.

Under concurrent batch load, the 429 current-build fights took a median 1.56 seconds and a 95th percentile of 3.53 seconds in the optimized CLI, with two above five seconds. This times combat only. In the Linux release app, three spot checks including file loading, projection and result delivery took 0.97, 1.06 and 2.57 seconds. These are individual baseline fights. A five-second budget for comparing several candidate purchases still needs a separate benchmark.

### Tournament results under newer rules

The [paired report](results.json) covers all 20,275 tournament rows. One concession has no layout. The detailed engine refused 62 fights and settled 20,212. Of those, 20,080 have a one-sided HP-loss label. On this shared subset, detailed combat predicted 19,294 winners correctly (96.1%) and the experimental fast simulator predicted 13,794 (68.7%). They agreed on the correct answer 13,407 times. Detailed alone was right 5,887 times, fast alone 387 times, and both missed 399.

Both reactor damage values matched the recorded HP changes in 11,071 of 20,212 settled fights (54.8%). Mean absolute error was 55.3 HP per reactor. This comparison mixes changed balance, upgraded deployments, imperfect HP labels and simulation errors. Use the same-build sample above to check fidelity. Keep the 387 fast-only wins as candidates for investigation.

The published inputs use [mechcore 35ee93db](https://github.com/qbisi/mechcore/tree/35ee93db11d068c7c55a787aa31d1f759fb8de80) and archive schema 1. The tournament run used 14 workers, the local run four. The report omits wall-clock timing for reproducible comparisons.
