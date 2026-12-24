# Round archive v1

These two gzip-compressed JSON Lines files contain 2,689 Mechabellum matches and 21,266 rounds, with one JSON object per line. Each round stores its own starting board, so a round that cannot be simulated does not affect later rounds. To verify the downloads, run `sha256sum -c SHA256SUMS` from this directory.

| Archive | Source | Matches | Rows |
| --- | --- | ---: | ---: |
| [tournaments-2340.jsonl.gz](tournaments-2340.jsonl.gz) | Tournament snapshot `2b38fc5b`, 18 event folders | 2,562 | 20,275 |
| [local.jsonl.gz](local.jsonl.gz) | Maintainer's replay collection, builds 2379 and 2386 | 127 | 991 |

All matches were played on older game builds. Each row carries two results: the recorded outcome and `simulated`, the result of the same deployment in the Mechcore simulator under build 2409 rules. Use `simulated` as the current result.

## Read a round

```python
import gzip
import json

with gzip.open("local.jsonl.gz", "rt", encoding="utf-8") as rows:
    for line in rows:
        row = json.loads(line)
        if row["simulated"]["status"] == "settled":
            blue, red = row["simulated"]["damage"]
            print(row["build"], row["round"], blue, red)
            break
```

- `simulated` holds the engine `revision`, a `status` and the reactor `damage` taken by blue and red. The status is `settled`, `refused`, `no_layout` or `unsupported_mode`. Only settled rows have damage.
- `build` is the game version the match was played on. `simulator_build` is the rule set of the combat-ready `layout`, 2409 for every row. Coordinates in `layout` are relative to each player's side. Rotate red by 180 degrees to get world coordinates.
- Identify rows by `(battle, round)`. Keep whole matches in the same train/test split. Hold out entire events to measure how well a model transfers between tournaments.
- [Tournament fields](../../docs/operations/00_development.md#round-jsonl-schema-1) include original decisions and pre-deployment units. The `layout` uses build 2409 prices and rules.
- Local rows store a `snapshot` with per-match seat numbers. In 1v1, seat 0 is blue and seat 1 is red. `projection` says how the layout was built or why it is missing.
- Exclude `next_hp`, `snapshot.outcome` and `simulated` from model inputs. A post-purchase `layout` also reveals the opponent's decisions, so using it to score earlier purchases would leak future information.

## Privacy and provenance

The export replaces battle IDs with pseudonyms keyed by a private salt, and player IDs with per-match seat numbers. It omits player names, user IDs, ratings, file paths and local dates. Gameplay IDs, random seeds, placements and tournament event folders remain for reproduction. Someone with the original replay can still recognize a distinctive game. Treat the data as pseudonymized.

## How much the rules changed the results

[results.json](results.json) compares the recorded and simulated results per archive. It matches the summary that [`eval-corpus`](../../docs/operations/00_development.md#score-the-published-round-archives) prints.

| Played on | Rounds | Simulated | Same winner | Same damage | Mean difference in damage per round |
| --- | ---: | ---: | ---: | ---: | ---: |
| 2340 (tournaments) | 20,275 | 20,248 | 19,338 of 20,116 (96.1%) | 10,971 of 20,248 (54.2%) | 113 |
| 2379 (local) | 559 | 522 | 510 of 513 (99.4%) | 395 of 458 (86.2%) | 25 |
| 2386 (local) | 432 | 427 | 417 of 424 (98.3%) | 329 of 373 (88.2%) | 32 |

The engine refused no round. The rounds without a result have no layout or are not 1v1.

The differences come from balance changes, converted deployments and incomplete recordings, so they do not measure how accurate the simulator is. Fights played on build 2409 do: all 89 fights with recorded damage from 13 local matches reproduce the exact value, and so do all 25 in the published 2409 fixtures.
