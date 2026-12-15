"""Unit tests for Phase 7 offline opponent and value evaluation."""

from __future__ import annotations

import gzip
import json
import pathlib
import tempfile
import unittest

from lab.coach import episodes, pipeline
from lab.training import opponent_value


def _make_player(
    hp: int,
    army: int,
    units: list[dict],
    actions: list[dict],
    unlocked: list[int],
) -> dict:
    return {
        "reactor_hp": hp,
        "estimated_army_value": army,
        "units": units,
        "actions": actions,
        "unlocked_units": unlocked,
    }


def _make_synthetic_corpus(path: pathlib.Path, num_battles: int = 10) -> None:
    """Write a small deterministic build-2386 1v1 corpus with diverse actions and zones."""
    rows: list[dict] = []
    for b in range(num_battles):
        winner = "0" if b % 2 == 0 else "1"
        battle_id = f"synthetic-battle-{b}"
        hp0 = 4000
        hp1 = 4000
        for r in range(1, 5):
            next_hp0 = hp0 - (400 if winner == "1" else 0)
            next_hp1 = hp1 - (400 if winner == "0" else 0)
            u0 = [{"instance_id": 1, "unit_id": 101, "level": 1, "tech_ids": [], "x": 50, "y": 80, "position_known": True}]
            u1 = [{"instance_id": 2, "unit_id": 102, "level": 1, "tech_ids": [], "x": -350, "y": 150, "position_known": True}]

            if r == 2:
                # Seat 0 buys unit 101 in front; seat 1 has no purchase with other action (upgrade).
                a0 = [{"kind": "buy", "instance_id": 1, "unit_id": 101, "position": {"x": 50, "y": 80}}, {"kind": "finish"}]
                a1 = [{"kind": "upgrade", "instance_id": 2}, {"kind": "finish"}]
            elif r == 3:
                # Seat 0 saves (no purchase, no other actions); seat 1 buys unit 102 in flank.
                a0 = [{"kind": "finish"}]
                a1 = [{"kind": "buy", "instance_id": 2, "unit_id": 102, "position": {"x": -350, "y": 150}}, {"kind": "finish"}]
            else:
                # Both buy.
                a0 = [{"kind": "buy", "instance_id": 1, "unit_id": 101, "position": {"x": 50, "y": 80}}, {"kind": "finish"}]
                a1 = [{"kind": "buy", "instance_id": 2, "unit_id": 102, "position": {"x": -350, "y": 150}}, {"kind": "finish"}]

            p0 = _make_player(hp0, 1000 + (300 if winner == "0" else 0), u0, a0, [101, 102])
            p1 = _make_player(hp1, 1000 + (300 if winner == "1" else 0), u1, a1, [101, 102])

            res0 = "win" if winner == "0" else "lose"
            res1 = "win" if winner == "1" else "lose"
            rows.append(
                {
                    "build": pipeline.TARGET_BUILD,
                    "mode": "1v1",
                    "battle": battle_id,
                    "round": r,
                    "snapshot": {
                        "players": {"0": p0, "1": p1},
                        "outcome": {
                            "players": [
                                {"player_id": "0", "result": res0, "reactor_hp_after": next_hp0},
                                {"player_id": "1", "result": res1, "reactor_hp_after": next_hp1},
                            ]
                        },
                    },
                }
            )
            hp0, hp1 = next_hp0, next_hp1

    with gzip.open(path, "wt", encoding="utf-8") as fh:
        for row in rows:
            fh.write(json.dumps(row) + "\n")


class TestPhase7(unittest.TestCase):
    def test_no_purchase_vs_saving_classification(self) -> None:
        self.assertEqual(
            opponent_value.classify_purchase_activity({"no_purchase": False, "actions": ["buy"]}),
            "purchase",
        )
        self.assertEqual(
            opponent_value.classify_purchase_activity({"no_purchase": True, "actions": ["upgrade"]}),
            "no_purchase_other_actions",
        )
        self.assertEqual(
            opponent_value.classify_purchase_activity({"no_purchase": True, "actions": []}, economy_verified=False),
            "saving_candidate",
        )
        self.assertEqual(
            opponent_value.classify_purchase_activity({"no_purchase": True, "actions": []}, economy_verified=True),
            "saving_verified",
        )

    def test_action_masking(self) -> None:
        scores = {"101": 0.7, "102": 0.2, "103": 0.9}
        masked = opponent_value.apply_action_mask(scores, {"101", "102"})
        self.assertEqual(masked, {"101": 0.7, "102": 0.2, "103": 0.0})
        self.assertEqual(opponent_value.apply_action_mask(scores, None), scores)
        self.assertEqual(opponent_value.apply_action_mask(scores, set()), scores)

    def test_run_end_to_end_contract_and_reproducibility(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            corpus = pathlib.Path(tmp) / "corpus.jsonl.gz"
            _make_synthetic_corpus(corpus, num_battles=12)

            result = opponent_value.run(corpus, seed=pipeline.DEFAULT_SEED)
            result_again = opponent_value.run(corpus, seed=pipeline.DEFAULT_SEED)
            serialized = json.dumps(result, sort_keys=True)
            self.assertEqual(serialized, json.dumps(result_again, sort_keys=True))

            self.assertEqual(result["schema"], "phase7-eval/v1")
            self.assertEqual(result["build"], pipeline.TARGET_BUILD)
            self.assertEqual(sum(result["dataset"]["split_battles"].values()), 12)
            self.assertTrue(result["evaluation_gate"]["checks"]["leak_free_split"])

            # No-purchase vs saving distinction present.
            np_info = result["no_purchase_analysis"]
            self.assertFalse(np_info["economy_verified"])
            all_activities = set()
            for counts in np_info["activity_counts"].values():
                all_activities.update(counts.keys())
            self.assertIn("purchase", all_activities)
            self.assertIn("no_purchase_other_actions", all_activities)
            self.assertIn("saving_candidate", all_activities)

            # Action masking metadata present.
            self.assertEqual(result["action_masking"]["zone_legal_set"], list(opponent_value.ZONES))
            self.assertTrue(result["action_masking"]["unlocked_mask_supported"])

            # Baselines & models present.
            opp_m = result["models"]["opponent_next_buy"]["metrics"]
            for key in ("baseline_uniform", "baseline_global_prior", "contextual_logistic", "contextual_logistic_masked"):
                self.assertIn(key, opp_m)

            zone_m = result["models"]["opponent_zone"]["metrics"]
            for key in ("baseline_uniform", "baseline_global_prior", "contextual_logistic"):
                self.assertIn(key, zone_m)

            val_m = result["models"]["value"]["metrics"]
            for key in ("baseline_constant_0.5", "baseline_hp_lead", "l2_logistic"):
                self.assertIn(key, val_m)

            # No raw battle identifiers leaked.
            self.assertNotIn("synthetic-battle-", serialized)

            # Sanity check that episodes module is wired.
            self.assertTrue(callable(episodes.episodes))


if __name__ == "__main__":
    unittest.main()
