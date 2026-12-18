"""Unit tests for Prio 5a scalable multi-task v3 training & pre-pack."""

import tempfile
from pathlib import Path
import unittest

import torch

from lab.training.v3_scale import (
    SCALE_WIDTH,
    SPATIAL_BASE_DIM,
    amp_setup,
    compute_spatial_features,
    train_model,
    transform_scale,
)


def _synthetic_packed(n_train=12, n_eval=6):
    torch.manual_seed(0)

    def make_split(n, source_id):
        u = torch.zeros(n, 4, SCALE_WIDTH)
        for i in range(n):
            for j in range(4):
                side = j % 2
                u[i, j, 0] = (j % 3) + 1
                u[i, j, 1] = side
                u[i, j, 2] = 50.0 * (1 if j < 2 else -1)
                u[i, j, 3] = 40.0 * (1 if side == 0 else -1)
                u[i, j, 4] = 80.0
                u[i, j, 8] = 1000.0
                u[i, j, 9] = 500.0
                u[i, j, 10] = 2.0
                u[i, j, 11] = 200.0
                u[i, j, 14] = 200.0
                u[i, j, 19] = 1.0
                u[i, j, -2] = float((i + j) % 2) if source_id == 0 else -1.0
                u[i, j, -1] = 0.5 if source_id == 0 else -1.0
        hp = torch.tensor([0.5 if i % 2 == 0 else -0.5 for i in range(n)])
        src = torch.full((n,), source_id, dtype=torch.int8)
        sp = compute_spatial_features(u)
        return {"units": u, "spatial": sp, "hp": hp, "source": src}

    tr = make_split(n_train, 0)
    sp_scale = tr["spatial"].square().mean(0).sqrt().clamp_min(1e-6)
    return {
        "vocab": torch.tensor([1, 2, 3]),
        "vocab_size": 5,
        "spatial_scale": sp_scale,
        "splits": {
            "train": tr,
            "val_local": make_split(n_eval, 1),
            "val_tournament": make_split(n_eval, 0),
            "test_local": make_split(n_eval, 1),
            "test_tournament": make_split(n_eval, 0),
        },
    }


class TestV3Scale(unittest.TestCase):
    def test_amp_setup_cpu(self):
        ctx, scaler, dtype = amp_setup("cpu")
        self.assertEqual(dtype, "float32")
        self.assertFalse(scaler.is_enabled())
        with ctx():
            pass

    def test_spatial_features_symmetry(self):
        packed = _synthetic_packed(4, 2)
        u = packed["splits"]["train"]["units"]
        sp = compute_spatial_features(u)
        self.assertEqual(sp.shape, (4, SPATIAL_BASE_DIM))
        u_swap = transform_scale(u, flip=False, swap=True)
        sp_swap = compute_spatial_features(u_swap)
        # All features except last (x*y) negate under swap
        self.assertTrue(torch.allclose(sp[:, :-1], -sp_swap[:, :-1], atol=1e-5))
        self.assertTrue(torch.allclose(sp[:, -1], sp_swap[:, -1], atol=1e-5))

    def test_train_and_resume_all_models(self):
        packed = _synthetic_packed()
        with tempfile.TemporaryDirectory() as tmp:
            save_dir = Path(tmp)
            for kind in ("spatial", "v3", "hybrid"):
                res = train_model(
                    kind,
                    packed,
                    epochs=1,
                    batch_size=4,
                    width=16,
                    device="cpu",
                    save_dir=save_dir,
                    max_steps=2,
                )
                self.assertIn("benchmark_a_local", res)
                self.assertIn("benchmark_b_tournament", res)
                self.assertTrue((save_dir / f"checkpoint_{kind}.pt").exists())
                self.assertTrue((save_dir / f"best_{kind}.pt").exists())

            # Resume v3 for epoch 2
            res2 = train_model(
                "v3",
                packed,
                epochs=2,
                batch_size=4,
                width=16,
                device="cpu",
                save_dir=save_dir,
                resume=True,
                max_steps=2,
            )
            self.assertGreaterEqual(res2["best_epoch"], 1)


if __name__ == "__main__":
    unittest.main()
