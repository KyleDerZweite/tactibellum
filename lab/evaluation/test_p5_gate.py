"""Unit tests for Prio 5c offline imitation/value metrics and rollout gate."""

import unittest

from lab.evaluation.p5_gate import (
    check_p5_gate,
    evaluate_offline_policy,
    summarize_rollouts,
)
from lab.training.policy_v3 import PolicyValueNet, make_synthetic_policy_pack


class TestP5Gate(unittest.TestCase):
    def test_evaluate_offline_policy(self):
        pack = make_synthetic_policy_pack(n_steps=20)
        model = PolicyValueNet(
            vocab_size=pack["vocab_size"],
            catalog_size=pack["catalog_size"],
            width=16,
        )
        metrics = evaluate_offline_policy(model, pack["train"])
        self.assertIn("action_type", metrics)
        self.assertIn("macro_f1", metrics["action_type"])
        self.assertIn("end_turn_f1", metrics["action_type"])
        self.assertIn("spatial", metrics)
        self.assertIn("value", metrics)
        self.assertEqual(metrics["value"]["count"], 20)

    def test_rollout_gate_pass_and_fail(self):
        summary = {
            "random_legal": summarize_rollouts(
                [{"hp_delta": -500, "illegal_or_aborted": False, "supply_utilization": 0.4, "latency_ms": 1.0}]
            ),
            "tb_actions_generate": summarize_rollouts(
                [{"hp_delta": -100, "illegal_or_aborted": False, "supply_utilization": 0.8, "latency_ms": 5.0}]
            ),
            "imitation_greedy": summarize_rollouts(
                [{"hp_delta": 200, "illegal_or_aborted": False, "supply_utilization": 0.9, "latency_ms": 8.0}]
            ),
        }
        gate = check_p5_gate(summary)
        self.assertTrue(gate["passed"])
        self.assertTrue(gate["zero_illegal"])

        # Any illegal action must fail the gate
        summary["imitation_greedy"]["illegal_or_aborted_rate"] = 0.01
        self.assertFalse(check_p5_gate(summary)["passed"])


if __name__ == "__main__":
    unittest.main()
