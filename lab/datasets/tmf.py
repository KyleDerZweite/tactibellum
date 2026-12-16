"""Audit local TMF pilot shards against the original Board V2 stream."""

import argparse
import json
from pathlib import Path


def audit(root: Path, boards: Path):
    import duckdb

    db = duckdb.connect(config={"threads": 2, "memory_limit": "1GB"})
    for name in (
        "match_meta",
        "raw_extensions",
        "raw_commands",
        "board_units",
        "round_outcomes",
        "unit_outcomes",
    ):
        db.read_parquet(
            str(root / "build=*" / "shard_*" / f"{name}.parquet"),
            hive_partitioning=False,
        ).create_view(name)
    expected = {}
    with boards.open() as stream:
        for line in stream:
            r = json.loads(line)
            if r["index"] in expected:
                raise ValueError("duplicate V2 index")
            expected[r["index"]] = (
                r["round"],
                r["damage"][1] - r["damage"][0],
                sum(len(r["layout"][s]["units"]) for s in ("blue", "red")),
                "mechcore_" + r["engine"],
            )
    actual = db.execute("""
        SELECT variant_id, o.round, o.hp_delta, count(*), o.evaluator
        FROM match_meta m JOIN round_outcomes o USING(match_id)
        JOIN board_units b USING(match_id,round)
        JOIN unit_outcomes u USING(match_id,round,squad_uid,evaluator)
        WHERE phase='pre_combat' AND source='counterfactual'
        AND parent_match_id IS NOT NULL AND position_known AND x IS NOT NULL AND y IS NOT NULL
        AND eff_total_hp>0 AND eff_unit_hp>0 AND model_count>0
        AND eff_range>=0 AND eff_speed>=0 AND eff_splash_radius>=0 AND eff_dps>=0
        AND survived IS NOT NULL AND remaining_hp_ratio BETWEEN 0 AND 1
        AND damage_dealt>=0 AND kills>=0
        AND o.winner=CASE WHEN hp_delta>0 THEN 0 WHEN hp_delta<0 THEN 1 ELSE -1 END
        GROUP BY variant_id,o.round,o.hp_delta,o.evaluator
    """).fetchall()
    if (
        len(actual) != len(expected)
        or {i: tuple(row) for i, *row in actual} != expected
    ):
        raise ValueError("Missing or invalid board, squad, stat or outcome")
    squads = sum(r[2] for r in expected.values())
    for name in (
        "match_meta",
        "raw_extensions",
        "round_outcomes",
        "board_units",
        "unit_outcomes",
    ):
        squad_table = name in ("board_units", "unit_outcomes")
        keys = "(match_id,round,squad_uid)" if squad_table else "match_id"
        count = squads if squad_table else len(expected)
        if db.execute(
            f"SELECT count(*),count(distinct {keys}) FROM {name}"
        ).fetchone() != (count, count):
            raise ValueError(f"Invalid cardinality in {name}")
    return {"boards": len(expected), "squads": squads}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("boards", type=Path)
    args = parser.parse_args()
    print(audit(args.root, args.boards))
