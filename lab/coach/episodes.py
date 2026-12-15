"""Export paired observations, decisions and transition checks for build 2386."""

import argparse
import collections
import gzip
import json
from pathlib import Path

from lab.coach import pipeline


def deployment(player):
    """Only recorded purchases count. A reinforcement can also create a new unit."""
    actions = [a for a in player.get("actions", []) if not a.get("undone")]
    if not any(a["kind"] == "finish" for a in actions):
        return None
    final = {u["instance_id"]: u for u in player["units"]}
    buys = []
    for action in actions:
        if action["kind"] != "buy":
            continue
        unit = final.get(action.get("instance_id"))
        point = unit if unit and unit.get("position_known", True) else action.get("position")
        zone = None
        if point:
            depth = abs(point["y"])
            zone = ("flank" if abs(point["x"]) > 300 else
                    "front" if depth <= 110 else "middle" if depth <= 210 else "back")
        buys.append({"unit": action.get("unit_id"), "zone": zone})
    return {"buys": buys, "no_purchase": not buys,
            "actions": [a["kind"] for a in actions if a["kind"] != "finish"]}


def observation(player, hp):
    # This is the last revealed board. Do not copy deployment logs or hidden next-round state.
    return {"hp": hp, "army": player["estimated_army_value"],
            "units": [{key: u.get(key) for key in ("unit_id", "level", "tech_ids", "item_id")}
                      | ({"x": u["x"], "y": u["y"]} if u.get("position_known", True) else {})
                      for u in player["units"]]}


def episodes(battles, counts):
    splits = pipeline.split_by_battle(len(battles))
    for index, battle in enumerate(battles):
        split = next(name for name, members in splits.items() if index in members)
        winner = pipeline.infer_match_winner(battle)
        for previous, current in zip(battle, battle[1:]):
            counts["pairs"] += 1
            if current["round"] != previous["round"] + 1:
                counts["gap"] += 1
                continue
            before, after = previous["snapshot"]["players"], current["snapshot"]["players"]
            outcomes = pipeline._player_outcome_map(previous)
            seats = ("0", "1")
            if set(before) != set(seats) or set(after) != set(seats):
                counts["invalid_seats"] += 1
                continue
            hp = {s: outcomes.get(s, {}).get("reactor_hp_after") for s in seats}
            if any(hp[s] is None or hp[s] <= 0 or hp[s] != after[s].get("reactor_hp") for s in seats):
                counts["unverified_hp"] += 1
                continue
            actions = {s: deployment(after[s]) for s in seats}
            if None in actions.values():
                counts["unfinished"] += 1
                continue
            counts["verified_pairs"] += 1
            for seat, other in (seats, seats[::-1]):
                yield {"schema": "coach-episode/v1", "build": pipeline.TARGET_BUILD,
                       "split": split, "episode": index, "round": current["round"], "seat": seat,
                       "observation": {"own": observation(before[seat], hp[seat]),
                                       "opponent": observation(before[other], hp[other])},
                       "targets": {"policy": actions[seat], "opponent": actions[other],
                                   "match_win": None if winner is None else int(winner == seat)},
                       "transition": {"hp_verified": True, "economy_verified": False,
                                      "xp_verified": False}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--corpus", type=Path, default=pipeline.DEFAULT_CORPUS)
    args = parser.parse_args()
    battles, _ = pipeline.load_2386_battles(args.corpus)
    counts = collections.Counter()
    with args.output.open("xb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as out:
        for record in episodes(battles, counts):
            out.write((json.dumps(record, sort_keys=True, separators=(",", ":")) + "\n").encode())
    print(json.dumps(counts, sort_keys=True))
    if not counts["verified_pairs"]:
        raise SystemExit("No verified transitions")


if __name__ == "__main__":
    main()
