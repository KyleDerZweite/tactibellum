"""Synthetic unit tests for lab.evaluation.transitions.py."""

from __future__ import annotations

import gzip
import json
import pathlib
import tempfile
import unittest

from lab.evaluation import transitions


def _make_unit(
    instance_id: str,
    unit_id: str = "28",
    level: int = 1,
    status: str = "existing",
    xp: float | None = 0.0,
) -> dict:
    unit: dict = {
        "instance_id": instance_id,
        "unit_id": unit_id,
        "level": level,
        "x": 0.0,
        "y": -100.0,
        "orientation": 0.0,
        "tech_ids": [],
        "status": status,
    }
    if xp is not None:
        unit["xp"] = xp
    return unit


def _make_player(
    seat: str,
    reactor_hp: int,
    supply_spent: float = 200.0,
    checkpoint_supply: float = 0.0,
    round_income: float | None = 200.0,
    unlocked_units: list[str] | None = None,
    units: list[dict] | None = None,
    actions: list[dict] | None = None,
) -> dict:
    player: dict = {
        "player_id": seat,
        "specialist_id": "20032",
        "active_officer_ids": ["20032"],
        "supply_spent": supply_spent,
        "checkpoint_supply": checkpoint_supply,
        "estimated_army_value": 1000.0,
        "deployments_used": 1,
        "reactor_hp": reactor_hp,
        "unlocked_units": unlocked_units if unlocked_units is not None else ["28", "10"],
        "active_spells": [],
        "tower_upgrades": [],
        "units": units if units is not None else [_make_unit("0", "28", 1, "existing", 10.0)],
        "actions": actions
        if actions is not None
        else [{"kind": "finish", "source_type": "PAD_Finish"}],
    }
    if round_income is not None:
        player["round_income"] = round_income
    return player


def _make_row(
    battle: str = "battle_1",
    round_num: int = 1,
    build: str = "2386",
    schema: int = 1,
    mode: str = "1v1",
    projection: str = "replay",
    p0: dict | None = None,
    p1: dict | None = None,
    outcome: dict | None = None,
) -> dict:
    return {
        "schema": schema,
        "build": build,
        "mode": mode,
        "map_id": "1031",
        "battle": battle,
        "round": round_num,
        "simulator_build": "2386",
        "projection": projection,
        "snapshot": {
            "round_number": round_num,
            "players": {
                "0": p0 if p0 is not None else _make_player("0", 1000),
                "1": p1 if p1 is not None else _make_player("1", 1000),
            },
            "outcome": outcome,
        },
    }


def _make_outcome(
    p0_before: int,
    p0_after: int,
    p1_before: int,
    p1_after: int,
    p0_result: str = "lose",
    p1_result: str = "win",
    p0_dmg: int | None = None,
    p1_dmg: int | None = None,
) -> dict:
    return {
        "source": "fight_result_list",
        "players": [
            {
                "player_id": "0",
                "result": p0_result,
                "reactor_hp_before": p0_before,
                "reactor_hp_after": p0_after,
                "damage_dealt": (p1_before - p1_after) if p0_dmg is None else p0_dmg,
                "alive_mech_count": 0 if p0_result == "lose" else 3,
            },
            {
                "player_id": "1",
                "result": p1_result,
                "reactor_hp_before": p1_before,
                "reactor_hp_after": p1_after,
                "damage_dealt": (p0_before - p0_after) if p1_dmg is None else p1_dmg,
                "alive_mech_count": 3 if p1_result == "win" else 0,
            },
        ],
    }


class TransitionVerifierTests(unittest.TestCase):
    def _write_rows(self, rows: list[dict], gzipped: bool = False) -> pathlib.Path:
        tmpdir = tempfile.TemporaryDirectory()
        self.addCleanup(tmpdir.cleanup)
        suffix = ".jsonl.gz" if gzipped else ".jsonl"
        path = pathlib.Path(tmpdir.name) / f"sample{suffix}"
        if gzipped:
            with gzip.open(path, "wt", encoding="utf-8") as handle:
                for row in rows:
                    handle.write(json.dumps(row) + "\n")
        else:
            with path.open("w", encoding="utf-8") as handle:
                for row in rows:
                    handle.write(json.dumps(row) + "\n")
        return path

    def test_clean_fully_observable_battle_passes(self) -> None:
        r1 = _make_row(
            round_num=1,
            p0=_make_player("0", 1000, supply_spent=150.0, checkpoint_supply=50.0, round_income=200.0),
            p1=_make_player("1", 1000, supply_spent=200.0, checkpoint_supply=0.0, round_income=200.0),
            outcome=_make_outcome(1000, 600, 1000, 1000, "lose", "win"),
        )
        r2 = _make_row(
            round_num=2,
            p0=_make_player(
                "0",
                600,
                supply_spent=400.0,
                checkpoint_supply=50.0,
                round_income=400.0,
                unlocked_units=["28", "10", "5"],
                units=[_make_unit("0", "28", 2, "existing", 50.0)],
            ),
            p1=_make_player(
                "1",
                1000,
                supply_spent=350.0,
                checkpoint_supply=50.0,
                round_income=400.0,
                unlocked_units=["28", "10"],
                units=[_make_unit("0", "28", 1, "existing", 40.0)],
            ),
            outcome=_make_outcome(600, 0, 1000, 1000, "lose", "win"),
        )
        non_2386 = _make_row(battle="old_battle", round_num=1, build="2379")

        path = self._write_rows([non_2386, r1, r2], gzipped=True)
        report = transitions.run(path)

        # Must be strictly JSON-serializable.
        serialized = json.dumps(report)
        self.assertIsInstance(serialized, str)

        self.assertTrue(report["summary"]["passed"])
        self.assertEqual(report["summary"]["non_target_build_rows"], 1)
        self.assertEqual(report["summary"]["target_build_rows"], 2)
        self.assertEqual(report["summary"]["transitions_checked"], 1)
        self.assertEqual(report["promotion_blockers"], [])
        self.assertEqual(report["coverage"]["battles_complete_terminal"], 1)

    def test_surfaces_supply_and_xp_observability_gaps(self) -> None:
        r1 = _make_row(
            round_num=1,
            p0=_make_player("0", 1000, round_income=None, units=[_make_unit("0", xp=None)]),
            p1=_make_player("1", 1000, round_income=None, units=[_make_unit("0", xp=None)]),
            outcome=_make_outcome(1000, 500, 1000, 1000, "lose", "win"),
        )
        r2 = _make_row(
            round_num=2,
            p0=_make_player("0", 500, round_income=None, units=[_make_unit("0", xp=None)]),
            p1=_make_player("1", 1000, round_income=None, units=[_make_unit("0", xp=None)]),
            outcome=_make_outcome(500, 0, 1000, 1000, "lose", "win"),
        )
        path = self._write_rows([r1, r2])
        report = transitions.run(path)

        self.assertFalse(report["summary"]["passed"])
        gap_codes = {g["code"] for g in report["gaps"]}
        blocker_codes = {b["code"] for b in report["promotion_blockers"]}
        self.assertIn("supply_income_carry_unobservable", gap_codes)
        self.assertIn("unit_xp_unobservable", gap_codes)
        self.assertIn("supply_income_carry_unobservable", blocker_codes)
        self.assertIn("unit_xp_unobservable", blocker_codes)

    def test_rejects_unknown_values(self) -> None:
        bad_schema = _make_row(battle="b_schema", schema=99)
        bad_mode = _make_row(battle="b_mode", mode="2v2")
        bad_fields = _make_row(
            battle="b_fields",
            projection="mystery_projection",
            p0=_make_player(
                "0",
                1000,
                actions=[{"kind": "teleport_cheese", "source_type": "PAD_Unknown"}],
                units=[_make_unit("0", status="teleported")],
            ),
            outcome=_make_outcome(1000, 0, 1000, 1000, "forfeit", "win"),
        )
        path = self._write_rows([bad_schema, bad_mode, bad_fields])
        report = transitions.run(path)

        self.assertFalse(report["summary"]["passed"])
        unknown_codes = {u["code"] for u in report["unknowns"]}
        self.assertTrue(
            {
                "unknown_schema",
                "unknown_mode",
                "unknown_projection",
                "unknown_action_kind",
                "unknown_unit_status",
                "unknown_outcome_result",
            }.issubset(unknown_codes)
        )

    def test_detects_hp_supply_xp_unlock_and_terminal_violations(self) -> None:
        r1 = _make_row(
            round_num=1,
            p0=_make_player(
                "0",
                1000,
                supply_spent=100.0,
                checkpoint_supply=100.0,
                round_income=200.0,
                unlocked_units=["28", "10"],
                units=[_make_unit("0", "28", level=2, xp=50.0)],
            ),
            p1=_make_player("1", 1000),
            # P0 already dies in round 1 (post_terminal_continuation)
            outcome=_make_outcome(1000, 0, 1000, 1000, "lose", "win"),
        )
        r2 = _make_row(
            round_num=2,
            p0=_make_player(
                "0",
                500,  # HP continuity mismatch (expected 0)
                supply_spent=100.0,
                checkpoint_supply=999.0,  # Supply balance mismatch
                round_income=400.0,
                unlocked_units=["28"],  # Unlock regression ("10" removed)
                units=[_make_unit("0", "28", level=1, xp=10.0)],  # Level regression
            ),
            p1=_make_player("1", 1000),
            # Both alive at end of replay -> non_terminal_battle_end
            outcome=_make_outcome(500, 400, 1000, 1000, "lose", "win"),
        )
        path = self._write_rows([r1, r2])
        report = transitions.run(path)

        self.assertFalse(report["summary"]["passed"])
        violation_codes = {v["code"] for v in report["violations"]}
        gap_codes = {g["code"] for g in report["gaps"]}
        self.assertIn("hp_continuity_mismatch", violation_codes)
        self.assertIn("supply_balance_mismatch", violation_codes)
        self.assertIn("unit_level_regression", violation_codes)
        self.assertIn("unlock_regression", violation_codes)
        self.assertIn("post_terminal_continuation", violation_codes)
        self.assertIn("non_terminal_battle_end", gap_codes)

    def test_missing_round_gap_and_concession_terminal(self) -> None:
        r1 = _make_row(
            round_num=1,
            p0=_make_player("0", 1000),
            p1=_make_player("1", 1000),
            outcome=_make_outcome(1000, 800, 1000, 1000, "lose", "win"),
        )
        r3 = _make_row(
            round_num=3,
            projection="concession",
            p0=_make_player("0", 500),
            p1=_make_player("1", 1000),
            outcome=None,
        )
        path = self._write_rows([r1, r3])
        report = transitions.run(path)

        gap_codes = {g["code"] for g in report["gaps"]}
        self.assertIn("missing_round_gap", gap_codes)
        self.assertEqual(report["coverage"]["battles_concession"], 1)
        self.assertEqual(report["summary"]["transitions_checked"], 0)


if __name__ == "__main__":
    unittest.main()
