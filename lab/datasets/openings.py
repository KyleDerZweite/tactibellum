"""Balanced, battle-disjoint opening boards for the native matrix generator."""
from lab.coach import pipeline


def select(path, per_split, round_number):
    if min(per_split, round_number) < 1:
        raise ValueError("Choose positive counts and rounds")
    battles, _ = pipeline.load_2386_battles(path)
    split = pipeline.split_by_battle(len(battles))
    for group in ("train", "test"):
        count = 0
        for index in sorted(split[group]):
            rows = battles[index]
            row = next((r for r in rows if r["round"] == round_number), None)
            if not row or row.get("projection") != "replay" or not row.get("layout"):
                continue
            snapshot = dict(row["snapshot"], outcome=None)
            snapshot["players"] = {
                seat: dict(player, actions=[]) for seat, player in snapshot["players"].items()
            }
            yield {"episode": index, "split": group, "snapshot": snapshot,
                   **{k: row[k] for k in ("build", "mode", "layout", "map_id")}}
            count += 1
            if count == per_split:
                break
        if count != per_split:
            raise ValueError(f"Only {count} eligible {group} openings for round {round_number}")
