"""Central TMF 0.4 corpus loader and audits."""

import argparse
import json
from pathlib import Path

MATCH_TABLES = frozenset(("match_meta", "raw_commands", "raw_extensions"))
OUTCOME_TABLES = frozenset(("round_outcomes", "unit_outcomes"))


def _round_value(name: str):
    if not name.startswith("round="):
        return None
    try:
        return int(name.split("=", 1)[1])
    except ValueError:
        return None


def paths(root, table, *, source=None, build=None, rounds=None, evaluator=None):
    """Return canonical parquet files for one table with partition filters."""
    root = Path(root)
    wanted_rounds = None if rounds is None else {
        int(round_value) for round_value in rounds
    }
    wanted_source = None if source is None else str(source)
    wanted_build = None if build is None else str(build)
    files = []
    if not root.exists():
        return files
    for source_dir in sorted(root.iterdir()):
        if not source_dir.is_dir() or not source_dir.name.startswith("source="):
            continue
        if wanted_source is not None and source_dir.name[7:] != wanted_source:
            continue
        for build_dir in sorted(source_dir.iterdir()):
            if not build_dir.is_dir() or not build_dir.name.startswith("build="):
                continue
            if wanted_build is not None and build_dir.name[6:] != wanted_build:
                continue
            if table in MATCH_TABLES:
                dirs = [build_dir / "matches"]
            else:
                dirs = []
                for round_dir in sorted(build_dir.iterdir()):
                    if not round_dir.is_dir():
                        continue
                    round_num = _round_value(round_dir.name)
                    if round_num is None:
                        continue
                    if wanted_rounds is not None and round_num not in wanted_rounds:
                        continue
                    if table in OUTCOME_TABLES:
                        outcomes = round_dir / "outcomes"
                        if not outcomes.is_dir():
                            continue
                        for eval_dir in sorted(outcomes.iterdir()):
                            if not eval_dir.is_dir() or not eval_dir.name.startswith(
                                "evaluator="
                            ):
                                continue
                            if (
                                evaluator is not None
                                and eval_dir.name[10:] != str(evaluator)
                            ):
                                continue
                            dirs.append(eval_dir)
                    else:
                        dirs.append(round_dir)
            for directory in dirs:
                exact = directory / f"{table}.parquet"
                if exact.exists():
                    files.append(exact)
                files.extend(sorted(directory.glob(f"{table}_part_*.parquet")))
    return sorted(files)


def register(
    db,
    root,
    table,
    *,
    view=None,
    source=None,
    build=None,
    rounds=None,
    evaluator=None,
    split=None,
):
    """Register one TMF table as a DuckDB view with optional partition filters."""
    files = paths(
        root,
        table,
        source=source,
        build=build,
        rounds=rounds,
        evaluator=evaluator,
    )
    if not files:
        raise FileNotFoundError(f"no {table} parquet files under {root}")
    view = view or table
    base = f"__tmf_{view}_base"
    db.execute(f'DROP VIEW IF EXISTS "{base}"')
    db.read_parquet(
        [str(path) for path in files],
        hive_partitioning=False,
    ).create_view(base)
    db.execute(f'DROP VIEW IF EXISTS "{view}"')
    if split is None:
        db.execute(f'CREATE VIEW "{view}" AS SELECT * FROM "{base}"')
        return
    splits = Path(root) / "splits.parquet"
    if not splits.exists():
        raise FileNotFoundError(f"missing {splits}")
    db.execute('DROP VIEW IF EXISTS "__tmf_splits"')
    db.read_parquet(str(splits), hive_partitioning=False).create_view("__tmf_splits")
    literal = str(split).replace("'", "''")
    db.execute(
        f'CREATE VIEW "{view}" AS SELECT t.* FROM "{base}" t '
        f'JOIN "__tmf_splits" s USING (match_id) WHERE s.split = \'{literal}\''
    )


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
        register(db, root, name, source="counterfactual")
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
        WHERE phase='pre_combat'
        AND m.parent_match_id IS NOT NULL AND position_known AND x IS NOT NULL AND y IS NOT NULL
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
        register(db, root, name, source="local")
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
