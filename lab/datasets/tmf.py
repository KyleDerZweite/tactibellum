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
        "board_context",
        "board_effects",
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
    if db.execute("""
        SELECT count(*), count(distinct (match_id,round,side))
        FROM board_context WHERE phase='pre_combat' AND side IN (0,1)
    """).fetchone() != (2 * len(expected),) * 2:
        raise ValueError("Missing or repeated side context")
    effects, unique, invalid = db.execute("""
        SELECT count(*), count(distinct (match_id,round,effect_uid)),
            countif(x IS NULL OR y IS NULL OR effect_id IS NULL OR phase!='pre_combat')
        FROM board_effects
    """).fetchone()
    if effects != unique or invalid:
        raise ValueError("Invalid spatial effects")
    return {"boards": len(expected), "squads": squads, "effects": effects}


def coverage(root: Path, observations: Path):
    """Compare category counts with the independent GRBR reducer on scored duels."""
    import duckdb

    db = duckdb.connect(config={"threads": 2, "memory_limit": "1GB"})
    for name in ("board_units", "board_effects", "board_context", "round_outcomes"):
        db.read_parquet(
            str(root / "build=*" / "shard_*" / f"{name}.parquet"),
            hive_partitioning=False,
        ).create_view(name)
    db.read_json(str(observations)).create_view("observations")
    result = db.execute("""
        WITH units AS (
            SELECT match_id, round, bit_or(special_flag_mask) flags
            FROM board_units WHERE phase='pre_combat' GROUP BY ALL
        ), effects AS (
            SELECT match_id, round, countif(kind='device') devices_seen,
                   countif(kind='targeted_spell') targets
            FROM board_effects WHERE phase='pre_combat' GROUP BY ALL
        ), context AS (
            SELECT match_id, round, count(distinct side) sides,
                   sum(len(global_spells)) globals,
                   sum(json_array_length(tower_actions)) towers
            FROM board_context WHERE phase='pre_combat' GROUP BY ALL
        ), gaps AS (
            SELECT a.id IS NULL OR coalesce(sides,0)!=2 AS missing_context,
                   a.devices>coalesce(devices_seen,0) AS missing_device,
                   a.spells>coalesce(targets,0)+globals AS missing_spell,
                   a.tower_upgrades>towers AS missing_tower,
                   a.debuff_units>0 AND flags&7=0 AS missing_debuff,
                   a.shield_units>0 AND flags&8=0 AS missing_shield
            FROM units u JOIN round_outcomes USING(match_id,round)
            LEFT JOIN effects USING(match_id,round)
            LEFT JOIN context USING(match_id,round)
            LEFT JOIN observations a ON lower(hex(u.match_id))=a.id AND u.round=a.round
            WHERE evaluator='grbr_ground_truth'
        )
        SELECT count(*) AS rounds, countif(missing_context OR missing_device OR
            missing_spell OR missing_tower OR missing_debuff OR missing_shield) AS gaps,
            countif(missing_device) AS devices, countif(missing_spell) AS spells,
            countif(missing_tower) AS towers, countif(missing_debuff) AS debuffs,
            countif(missing_shield) AS shields FROM gaps
    """)
    return dict(zip([c[0] for c in result.description], result.fetchone()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("boards", type=Path)
    parser.add_argument("--recorded", action="store_true", help="Compare replay shards with tmf audit JSONL")
    args = parser.parse_args()
    print((coverage if args.recorded else audit)(args.root, args.boards))
