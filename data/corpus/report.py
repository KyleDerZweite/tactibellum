"""Reproduce the paired benchmark from both eval-corpus prediction files."""

from collections import Counter, defaultdict
from pathlib import Path
import gzip
import json
import sys


def compare(archive, predictions):
    groups = defaultdict(Counter)
    matches = set()
    seen = set()
    with gzip.open(archive, "rt", encoding="utf-8") as rows, predictions.open() as scores:
        for raw, prediction in zip(rows, scores, strict=True):
            row, score = json.loads(raw), json.loads(prediction)
            key = tuple(row[k] for k in ("battle", "round", "build"))
            if key in seen or key != tuple(score[k] for k in ("battle", "round", "build")):
                raise ValueError(f"duplicate or mismatched row in {archive.name}")
            seen.add(key)
            matches.add(row["battle"])
            source = row.get("projection", "upgrade")
            stats = groups[f"{row['build']} / {source}"]
            stats["rows"] += 1
            stats[score["status"]] += 1
            if score["status"] != "settled":
                continue
            damage, actual = score["damage"], score["observed_damage"]
            if actual is not None:
                stats["damage_pairs"] += 1
                stats["exact_damage"] += int(damage == actual)
                stats["absolute_error"] += sum(abs(a - b) for a, b in zip(damage, actual, strict=True))
            winner = score["observed"]
            if winner is None:
                continue
            hit = damage[winner] == 0 and damage[1 - winner] > 0
            stats["scored"] += 1
            stats["correct"] += int(hit)
            if score["fast_ran"]:
                fast_hit = score["fast_winner"] == winner
                stats[("neither", "fast_only", "detailed_only", "both")[2 * hit + fast_hit]] += 1
    return {"matches": len(matches), "rows": len(seen), "groups": groups}


if __name__ == "__main__":
    root = Path(__file__).parent
    scores = Path(sys.argv[1])
    results = {
        name: compare(root / f"{name}.jsonl.gz", scores / f"{name}.scores.jsonl")
        for name in ("local", "tournaments-2340")
    }
    print(json.dumps(results, indent=2, sort_keys=True))
