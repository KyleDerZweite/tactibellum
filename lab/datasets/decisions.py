"""Audit decision-table alignment, visibility and terminal actions."""

from pathlib import Path
import argparse


def audit(root, *, tournaments=False):
    import duckdb

    db = duckdb.connect(config={"threads": 2, "memory_limit": "1GB"})
    for table in ("match_meta", "round_offers", "round_states", "atomic_steps"):
        db.read_parquet(
            str(root / "build=*" / "shard_*" / f"{table}.parquet"),
            hive_partitioning=False,
        ).create_view(table)
    states, keys, invalid = db.execute("""
        SELECT count(*), count(distinct(match_id,round,perspective)),
            countif(phase IS DISTINCT FROM 'pre_decision' OR perspective NOT IN (0,1)
                OR self_supply IS NULL OR tech_loadout IS NULL OR inventory IS NULL
                OR enemy_supply_est IS NOT NULL OR json_exists(self_state,'$.random_state')
                OR json_exists(self_state,'$.reinforce_choice') OR json_exists(self_state,'$.actions')
                OR json_exists(self_state,'$.supply') OR json_exists(self_state,'$.next_hp'))
        FROM round_states
    """).fetchone()
    if not states or states != keys or invalid:
        raise ValueError(f"Invalid decision observations: {states}, {keys}, {invalid}")
    hidden = db.execute("""
        SELECT count(*) FROM (
            SELECT unnest(json_keys(visible_enemy_units, '$[*]')) AS fields FROM round_states
        )
        WHERE NOT list_has_all(
            ['index','name','level','position','rotated','equipments'], fields)
    """).fetchone()[0]
    if hidden:
        raise ValueError(f"{hidden} enemy formations with non-public fields")
    db.execute("""
        CREATE VIEW sequences AS SELECT match_id,round,side AS perspective,
          count(*) AS steps, min(step_idx) AS first_step,max(step_idx) AS last_step,
          count(distinct step_idx) AS indices, countif(action_type='end_turn') AS terminals,
          arg_max(action_type,step_idx) AS final_action
        FROM atomic_steps GROUP BY ALL
    """)
    errors = db.execute("""
        SELECT count(*) FROM sequences FULL JOIN round_states USING(match_id,round,perspective)
        WHERE round>0 AND (phase IS NULL OR steps IS NULL OR first_step!=0 OR last_step!=steps-1
          OR steps!=indices OR terminals!=1 OR final_action!='end_turn')
    """).fetchone()[0]
    if errors:
        raise ValueError(f"{errors} broken sequences")
    bad = db.execute("""
        SELECT count(*) FROM atomic_steps WHERE action_type IN ('move','buy_place')
        AND (x IS NULL OR y IS NULL OR anchor_id IS NULL OR snap_distance_m IS NULL
          OR x%5!=0 OR y%5!=0 OR snap_distance_m!=0 OR rotated IS NULL
          OR abs(x)>360 OR abs(y)>310 OR anchor_id!=
          (round((y+310)/5)*145+round((x+360)/5))*2+cast(rotated as int))
    """).fetchone()[0]
    if bad:
        raise ValueError(f"{bad} invalid placements")
    offers, chosen = db.execute(
        "SELECT count(*),countif(chosen) FROM round_offers"
    ).fetchone()
    picks, steps = db.execute(
        "SELECT countif(action_type='pick_card'),count(*) FROM atomic_steps"
    ).fetchone()
    if chosen != picks:
        raise ValueError(f"{chosen} chosen offers but {picks} picks")
    unmatched = db.execute("""
        SELECT count(*) FROM (
            SELECT match_id, round, side, offer_id FROM round_offers WHERE chosen
            EXCEPT ALL
            SELECT match_id, round, side, target_unit_or_tech_id FROM atomic_steps
            WHERE action_type='pick_card'
        )
    """).fetchone()[0]
    if unmatched:
        raise ValueError(f"{unmatched} chosen offers without a matching pick")
    if tournaments:
        missing = db.execute("""
            SELECT count(*) FROM match_meta m, range(1,m.total_rounds+1) r(n), range(2) p(s)
            WHERE NOT EXISTS (SELECT 1 FROM round_states a
                WHERE a.match_id=m.match_id AND a.round=r.n AND a.perspective=p.s)
        """).fetchone()[0]
        if missing:
            raise ValueError(f"{missing} missing tournament perspectives")
    return dict(states=states, steps=steps, offers=offers, chosen=chosen)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--tournaments", action="store_true")
    args = parser.parse_args()
    print(audit(args.root, tournaments=args.tournaments))
