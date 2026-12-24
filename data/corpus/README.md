# Round archive v1

The two gzip streams contain 2,689 matches and 21,266 rounds. Read them one JSON object per line. Each fight has its own starting state, so a failed fight never changes a later deployment. To verify the downloads, run `sha256sum -c SHA256SUMS` from this directory.

| Archive | Source | Matches | Rows |
| --- | --- | ---: | ---: |
| [tournaments-2340.jsonl.gz](tournaments-2340.jsonl.gz) | Tournament snapshot `2b38fc5b`, 18 event folders | 2,562 | 20,275 |
| [local.jsonl.gz](local.jsonl.gz) | Maintainer's replay collection, builds 2379 and 2386 | 127 | 991 |

All matches were played on deprecated builds. Each row therefore carries two results: what the match recorded back then, and `simulated`, the result of the same deployment in Mechcore under build 2409 rules. Use `simulated` as the current result.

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
- `build` is the version the match was played on. `simulator_build` names the rules of the combat-ready `layout`, which is 2409 for every row. Coordinates inside a layout are side-local. Rotate red by 180 degrees for world coordinates.
- Join on `(battle, round)`. Keep whole matches in the same train/test split. Hold out entire events when evaluating tournament transfer.
- [Tournament fields](../../docs/operations/00_development.md#round-jsonl-schema-1) include original decisions and pre-deployment units. The layout uses upgraded prices and rules.
- Local rows store a `snapshot` with match-local seats. In 1v1, seat 0 is blue and seat 1 is red. `projection` says how the layout was built or why it is missing.
- Exclude `next_hp`, `snapshot.outcome` and `simulated` from model inputs. A post-purchase layout also reveals the opposing decisions, so using that board to rank earlier purchases would leak future information.

## Privacy and provenance

The export replaces battle IDs with keyed pseudonyms and player IDs with match-local seat numbers. It omits player names, user IDs, ratings, raw paths and local dates. The source salt is private. Gameplay IDs, random seeds, placements and tournament event folders remain for reproduction. Someone with the original replay can still match a distinctive game. Treat the data as pseudonymized.

## How much the rules changed the results

[results.json](results.json) compares both results of every row. It is the summary that [`eval-corpus`](../../docs/operations/00_development.md#score-the-published-round-archives) prints.

| Played on | Rounds | Simulated | Same winner | Same damage | Mean difference in damage per round |
| --- | ---: | ---: | ---: | ---: | ---: |
| 2340 (tournaments) | 20,275 | 20,248 | 19,338 of 20,116 (96.1%) | 10,971 of 20,248 (54.2%) | 113 |
| 2379 (local) | 559 | 522 | 510 of 513 (99.4%) | 395 of 458 (86.2%) | 25 |
| 2386 (local) | 432 | 427 | 417 of 424 (98.3%) | 329 of 373 (88.2%) | 32 |

The engine refused none of the rounds. The rest have no layout or were not played 1v1.

The difference mixes changed balance, upgraded deployments and incomplete recordings. It does not measure how exact the engine is. Same-build fights do: in 13 local matches of build 2409, 89 of 89 fights with recorded damage settle on the exact value, and so do all 25 in the published 2409 fixtures.
