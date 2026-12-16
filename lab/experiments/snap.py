"""Summarize paired Mechcore damage and placement errors on the same rounds."""

import json
import statistics
import sys


def compare(before, after):
    distances = [d for row in after for d in row["distances"]]
    pairs = [
        row
        for old, row in zip(before, after, strict=True)
        if old["snapped"] is not None and row["snapped"] is not None
    ]

    def margin(pair):
        return pair[1] - pair[0]

    def sign(value):
        return (value > 0) - (value < 0)

    margins = [(margin(r["original"]), margin(r["snapped"])) for r in pairs]
    return dict(
        rounds=len(after),
        placed=len(distances),
        missed=sum(r["missed"] for r in after),
        exact=sum(d == 0 for d in distances),
        within_10m=sum(d <= 10 for d in distances),
        mean_m=statistics.mean(distances),
        p95_m=statistics.quantiles(distances, n=100)[94],
        rotation_changes=sum(r["rotation_changes"] for r in after),
        changed=sum(r["changed"] for r in after),
        refused=sum(r["snapped"] is None and r["original"] is not None for r in after),
        paired=len(pairs),
        outcome_changes=sum(sign(a) != sign(b) for a, b in margins),
        hp_mae=statistics.mean(abs(a - b) for a, b in margins),
    )


if __name__ == "__main__":
    with open(sys.argv[1]) as first, open(sys.argv[2]) as second:
        legacy, grid = list(map(json.loads, first)), list(map(json.loads, second))
    for a, b in zip(legacy, grid, strict=True):
        if any(a[k] != b[k] for k in ("battle", "round", "original")):
            raise ValueError("Mismatched paired boards")
    print(
        json.dumps(
            {"legacy": compare(grid, legacy), "grid": compare(legacy, grid)}, indent=2
        )
    )
