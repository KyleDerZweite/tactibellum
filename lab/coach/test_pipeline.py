#!/usr/bin/env python3
"""Unit tests for the Tactibellum offline coaching ML pipeline."""

from __future__ import annotations

import json
import math
import pathlib
import tempfile
import unittest

from lab.coach import pipeline

CORPUS_PATH = pathlib.Path("data/corpus/local.jsonl.gz")
MODEL_PATH = pathlib.Path("lab/coach/model.json")


class TestCoachPipeline(unittest.TestCase):
    def test_load_2386_only(self) -> None:
        battles, stats = pipeline.load_2386_battles(CORPUS_PATH)
        self.assertGreater(stats["rows_other_build"], 0)
        self.assertEqual(stats["rows_2386"], 432)
        self.assertEqual(stats["battles_2386"], len(battles))
        for rounds in battles:
            prev_round = 0
            for row in rounds:
                self.assertEqual(str(row["build"]), "2386")
                self.assertGreater(int(row["round"]), prev_round)
                prev_round = int(row["round"])

    def test_split_by_battle_disjoint(self) -> None:
        split = pipeline.split_by_battle(57, seed=pipeline.DEFAULT_SEED)
        self.assertEqual(len(split["train"] & split["val"]), 0)
        self.assertEqual(len(split["train"] & split["test"]), 0)
        self.assertEqual(len(split["val"] & split["test"]), 0)
        self.assertEqual(len(split["train"] | split["val"] | split["test"]), 57)

    def test_transitions_no_future_leakage(self) -> None:
        battles, _ = pipeline.load_2386_battles(CORPUS_PATH)
        transitions = pipeline.build_transitions(battles)
        self.assertGreater(len(transitions), 0)
        for t in transitions:
            self.assertEqual(t["next_round"], t["round"] + 1)
            self.assertEqual(len(t["value_features"]), len(pipeline.VALUE_FEATURES))
            for val in t["value_features"]:
                self.assertTrue(math.isfinite(val))
            for uid in t["policy_buys"] + t["opponent_buys"]:
                self.assertTrue(uid.isdigit())

    def test_exported_model_contract_and_no_ids(self) -> None:
        self.assertTrue(MODEL_PATH.exists(), "Run pipeline.py to generate lab/coach/model.json first")
        raw = MODEL_PATH.read_text(encoding="utf-8")
        data = json.loads(raw)

        # Shared Rust contract: top-level policy and opponent map numeric unit ID strings to nonnegative f64.
        for key in ("policy", "opponent"):
            self.assertIn(key, data)
            mapping = data[key]
            self.assertIsInstance(mapping, dict)
            self.assertGreater(len(mapping), 0)
            for uid, prob in mapping.items():
                self.assertIsInstance(uid, str)
                self.assertTrue(uid.isdigit(), f"Non-numeric unit ID in {key}: {uid}")
                self.assertIsInstance(prob, (int, float))
                self.assertTrue(math.isfinite(prob))
                self.assertGreaterEqual(prob, 0.0)

        # Value model contract.
        val = data["value"]
        self.assertEqual(len(val["feature_names"]), len(val["weights"]))
        self.assertEqual(len(val["feature_names"]), len(val["means"]))
        self.assertEqual(len(val["feature_names"]), len(val["stds"]))
        self.assertTrue(math.isfinite(val["bias"]))

        # No raw battle/player identifiers in serialized output.
        for forbidden in ("battle_id", "player_name", "user_id", "steam_id"):
            self.assertNotIn(forbidden, raw.lower())

    def test_unknown_final_does_not_inherit_a_previous_win(self) -> None:
        previous = {"snapshot": {"outcome": {"players": [
            {"player_id": "0", "result": "win"}, {"player_id": "1", "result": "lose"}
        ]}}}
        self.assertIsNone(pipeline.infer_match_winner([previous, {}]))

    def test_reproducibility(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out1 = pathlib.Path(tmp) / "m1.json"
            out2 = MODEL_PATH
            pipeline.run_pipeline(CORPUS_PATH, out1, seed=2386)
            self.assertEqual(out1.read_text(encoding="utf-8"), out2.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
