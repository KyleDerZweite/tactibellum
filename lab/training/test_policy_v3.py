"""Unit tests for Prio 5b factorized Policy + Value network, mirroring, and legality masks."""

import tempfile
from pathlib import Path
import unittest

import torch

from lab.training.policy_v3 import (
    ACTION_TYPE_TO_ID,
    GLOBAL_CTX_DIM,
    PolicyValueNet,
    compute_policy_value_loss,
    make_synthetic_policy_pack,
    masked_cross_entropy,
    mirror_step_tensors,
    step_loss_masks,
    swap_lr_name,
    train_policy,
)


class TestPolicyV3(unittest.TestCase):
    def test_horizontal_mirror_swaps_x_and_lr_towers(self):
        pack = make_synthetic_policy_pack(n_steps=4)
        u = pack["train"]["units"]
        ctx = pack["train"]["global_ctx"]
        cands = pack["train"]["spatial_cands"]

        u_m, ctx_m, cands_m = mirror_step_tensors(u, ctx, cands)
        # x coordinate negated, y unchanged
        self.assertTrue(torch.allclose(u_m[:, :, 2], -u[:, :, 2]))
        self.assertTrue(torch.allclose(u_m[:, :, 3], u[:, :, 3]))
        # spatial candidates x negated, y and rot unchanged
        self.assertTrue(torch.allclose(cands_m[..., 0], -cands[..., 0]))
        self.assertTrue(torch.allclose(cands_m[..., 1:], cands[..., 1:]))
        # Left/Right tower levels & debuffs swapped
        self.assertTrue(torch.allclose(ctx_m[:, 5], ctx[:, 6]))
        self.assertTrue(torch.allclose(ctx_m[:, 6], ctx[:, 5]))
        self.assertTrue(torch.allclose(ctx_m[:, 7], ctx[:, 8]))
        self.assertTrue(torch.allclose(ctx_m[:, 8], ctx[:, 7]))
        self.assertTrue(torch.allclose(ctx_m[:, 9], ctx[:, 10]))
        self.assertTrue(torch.allclose(ctx_m[:, 10], ctx[:, 9]))
        # Mirroring twice is identity
        u_mm, ctx_mm, cands_mm = mirror_step_tensors(u_m, ctx_m, cands_m)
        self.assertTrue(torch.allclose(u_mm, u))
        self.assertTrue(torch.allclose(ctx_mm, ctx))
        self.assertTrue(torch.allclose(cands_mm, cands))

    def test_swap_lr_name(self):
        self.assertEqual(swap_lr_name("LeftTowerBoost"), "RightTowerBoost")
        self.assertEqual(swap_lr_name("RightTowerBoost"), "LeftTowerBoost")
        self.assertEqual(swap_lr_name("left_flank_attack"), "right_flank_attack")
        self.assertEqual(swap_lr_name("neutral_buff"), "neutral_buff")

    def test_audit_edge_case_masks(self):
        # Concede and repeated_move are completely masked out
        self.assertEqual(step_loss_masks("concede"), (False, False, False))
        self.assertEqual(
            step_loss_masks("move", is_repeated_move=True), (False, False, False)
        )
        # Default landing masks spatial loss only
        self.assertEqual(
            step_loss_masks("buy_place", is_default_landing=True), (True, True, False)
        )
        # Normal buy_place trains all 3 heads
        self.assertEqual(
            step_loss_masks("buy_place", is_default_landing=False), (True, True, True)
        )
        # EndTurn trains only action_type
        self.assertEqual(step_loss_masks("end_turn"), (True, False, False))

    def test_strict_legal_mask_ignores_illegal_logits(self):
        # Illegal logit is huge (+1000), legal logit is 0 -> loss should be ~0 for legal target 0
        logits = torch.tensor([[0.0, 1000.0, 1000.0]])
        targets = torch.tensor([0])
        legal = torch.tensor([[True, False, False]])
        loss = masked_cross_entropy(logits, targets, legal)
        self.assertAlmostEqual(float(loss), 0.0, places=5)

    def test_smoke_train_and_resume(self):
        pack = make_synthetic_policy_pack(n_steps=24)
        with tempfile.TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            res = train_policy(
                pack,
                epochs=1,
                batch_size=8,
                width=16,
                device="cpu",
                save_dir=save_dir,
                max_steps=2,
            )
            self.assertEqual(res["amp_dtype"], "float32")
            self.assertTrue((save_dir / "checkpoint_policy_v3.pt").exists())
            self.assertTrue((save_dir / "best_policy_v3.pt").exists())

            res2 = train_policy(
                pack,
                epochs=2,
                batch_size=8,
                width=16,
                device="cpu",
                save_dir=save_dir,
                resume=True,
                max_steps=2,
            )
            self.assertGreaterEqual(res2["steps_done"], 1)


if __name__ == "__main__":
    unittest.main()
