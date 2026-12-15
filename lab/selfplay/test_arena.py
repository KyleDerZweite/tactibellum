#!/usr/bin/env python3
"""Unit tests for lab/selfplay/arena.py."""

from __future__ import annotations

import dataclasses
import json
import math
import pathlib
import tempfile
import unittest

from lab.selfplay import arena


def _write_jsonl(path: pathlib.Path, rows: list[dict]) -> None:
    with path.open("w", encoding="utf-8") as fh:
        for row in rows:
            fh.write(json.dumps({"schema": "payoff/v1", "build": "2386", **row}) + "\n")


def _make_dominated_dataset(n_train_battles: int = 12, n_test_battles: int = 12) -> list[dict]:
    """Synthetic dataset where 'Buy Vulcan' strictly dominates 'Save' and 'Buy Crawler'."""
    actions = ["Save", "Buy Vulcan", "Buy Crawler"]
    # Blue margin: Vulcan beats both Save and Crawler; Save loses to Vulcan, ties Save, loses to Crawler.
    matrix = [
        [0.0, -300.0, -100.0],   # Save
        [300.0, 0.0, 200.0],     # Buy Vulcan
        [100.0, -200.0, 0.0],    # Buy Crawler
    ]
    rows: list[dict] = []
    for b in range(n_train_battles):
        for r in (1, 5):
            rows.append(
                {
                    "battle": f"anon_train_{b:03d}",
                    "round": r,
                    "split": "train",
                    "own_actions": actions,
                    "enemy_actions": actions,
                    "matrix": matrix,
                }
            )
    for b in range(n_test_battles):
        for r in (1, 5):
            rows.append(
                {
                    "battle": f"anon_test_{b:03d}",
                    "round": r,
                    "split": "test",
                    "own_actions": actions,
                    "enemy_actions": actions,
                    "matrix": matrix,
                }
            )
    return rows


class TestSelfPlayArena(unittest.TestCase):
    def test_observation_contains_no_unseen_information(self) -> None:
        fields = {f.name for f in dataclasses.fields(arena.Observation)}
        self.assertEqual(fields, {"round_number", "legal_actions"})
        for forbidden in ("enemy_actions", "matrix", "battle", "split"):
            self.assertNotIn(forbidden, fields)

    def test_masked_policy_ignores_illegal_actions(self) -> None:
        policy = arena.MaskedLinearPolicy(
            weights={
                "act:illegal mega unit": 100.0,
                "act:save": 0.5,
                "act:buy fang": 1.5,
            }
        )
        obs = arena.Observation(round_number=2, legal_actions=("Save", "Buy Fang"))
        probs = policy.action_probs(obs)
        self.assertEqual(len(probs), 2)
        self.assertAlmostEqual(sum(probs), 1.0, places=9)
        self.assertGreater(probs[1], probs[0])
        self.assertTrue(all(math.isfinite(p) and p >= 0.0 for p in probs))

    def test_seat_swapping_cancels_asymmetric_seat_bias(self) -> None:
        # Matrix strongly favors blue (+500 everywhere), even for identical policies.
        rec = arena.MatrixRecord(
            battle="b0",
            round_number=3,
            split="test",
            own_actions=("Save", "Buy Fang"),
            enemy_actions=("Save", "Buy Fang"),
            matrix=((500.0, 500.0), (500.0, 500.0)),
        )
        u1 = arena.UniformPolicy("u1")
        u2 = arena.UniformPolicy("u2")
        res = arena.evaluate_paired_seat_swapped(u1, u2, [rec], seed=7)
        self.assertEqual(res["illegal_actions"], 0)
        self.assertAlmostEqual(res["paired_margin"]["mean"], 0.0, places=9)
        self.assertAlmostEqual(res["paired_win_rate"]["mean"], 0.5, places=9)
        self.assertAlmostEqual(res["paired_win_rate_diff"]["mean"], 0.0, places=9)
        self.assertAlmostEqual(res["blue_seat_win_rate"], 1.0, places=9)
        self.assertAlmostEqual(res["red_seat_win_rate"], 0.0, places=9)

    def test_rejects_battle_split_leakage(self) -> None:
        rows = [
            {
                "battle": "shared_battle",
                "round": 1,
                "split": "train",
                "own_actions": ["Save", "A"],
                "enemy_actions": ["Save", "B"],
                "matrix": [[0.0, -10.0], [10.0, 0.0]],
            },
            {
                "battle": "shared_battle",
                "round": 2,
                "split": "test",
                "own_actions": ["Save", "A"],
                "enemy_actions": ["Save", "B"],
                "matrix": [[0.0, -10.0], [10.0, 0.0]],
            },
        ]
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "leaked.jsonl"
            _write_jsonl(path, rows)
            with self.assertRaisesRegex(ValueError, "leakage"):
                arena.run(path, seed=42)

    def test_run_learns_dominant_policy_and_is_deterministic_json(self) -> None:
        rows = _make_dominated_dataset()
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "payoffs.jsonl"
            _write_jsonl(path, rows)

            res1 = arena.run(path, seed=42)
            res2 = arena.run(path, seed=42)

            # Strict determinism and JSON serializability without NaN/Inf.
            raw1 = json.dumps(res1, sort_keys=True, allow_nan=False)
            raw2 = json.dumps(res2, sort_keys=True, allow_nan=False)
            self.assertEqual(raw1, raw2)

            # Explicit single-round scope guardrails.
            self.assertTrue(res1["scope"]["single_round_simultaneous_matrix_only"])
            self.assertFalse(res1["scope"]["multi_round_rollout"])

            # Zero illegal actions in training and evaluation.
            self.assertEqual(res1["training"]["illegal_actions"], 0)
            self.assertEqual(res1["evaluation"]["illegal_actions"], 0)

            # Beats uniform and save_only on held-out battles with 95% CI > 0.
            vs_uniform = res1["evaluation"]["matchups"]["uniform"]
            vs_save = res1["evaluation"]["matchups"]["save_only"]
            self.assertEqual(vs_uniform["battles"], 12)
            self.assertGreater(vs_uniform["paired_win_rate"]["mean"], 0.65)
            self.assertGreater(vs_uniform["paired_win_rate_diff"]["ci_low"], 0.0)
            self.assertGreater(vs_uniform["paired_margin"]["ci_low"], 0.0)

            self.assertGreater(vs_save["paired_win_rate"]["mean"], 0.80)
            self.assertGreater(vs_save["paired_win_rate_diff"]["ci_low"], 0.0)
            self.assertGreater(vs_save["paired_margin"]["ci_low"], 0.0)


if __name__ == "__main__":
    unittest.main()
