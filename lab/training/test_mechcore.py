"""Unit tests for research-only Mechcore antisymmetric MLP surrogate training."""

from __future__ import annotations

import gzip
import io
import json
import math
import pathlib
import tempfile
import unittest
from contextlib import redirect_stdout

import numpy as np

from lab.training import mechcore


def _write_synthetic_jsonl(
    path: pathlib.Path,
    *,
    num_battles: int = 30,
    rounds_per_battle: int = 4,
    feature_dim: int = 6,
    seed: int = 123,
    gzip_output: bool = False,
) -> None:
    """Generate a deterministic, antisymmetric, nonlinear build-2386 JSONL dataset."""
    rng = np.random.default_rng(seed)
    rows: list[dict] = []
    idx = 0
    for b in range(num_battles):
        battle_id = f"local-anon-battle-{b:04d}"
        for r in range(1, rounds_per_battle + 1):
            x = rng.normal(0.0, 1.0, size=feature_dim)
            # Odd (antisymmetric) nonlinear signal: f(-x) = -f(x).
            signal = (
                1.6 * x[0]
                - 1.2 * x[1]
                + 1.8 * math.tanh(2.0 * x[2]) * (x[3] * x[3])
                - 1.4 * x[0] * (x[1] * x[1])
                + 0.7 * (x[4] ** 3)
            )
            if abs(signal) < 0.08:
                winner = 0
                damage = [100.0, 100.0]
            elif signal > 0.0:
                winner = 1
                damage = [50.0, 50.0 + abs(signal) * 100.0]
            else:
                winner = -1
                damage = [50.0 + abs(signal) * 100.0, 50.0]

            rows.append(
                {
                    "schema": 1,
                    "index": idx,
                    "battle": battle_id,
                    "round": r,
                    "build": "2386",
                    "features": [round(float(v), 6) for v in x],
                    "damage": [round(damage[0], 3), round(damage[1], 3)],
                    "winner": winner,
                }
            )
            idx += 1

    opener = gzip.open if gzip_output else open
    with opener(path, "wt", encoding="utf-8") as fh:
        for row in rows:
            fh.write(json.dumps(row) + "\n")


class TestMechcoreSurrogate(unittest.TestCase):
    def test_exact_tanh_antisymmetry(self) -> None:
        mlp = mechcore.AntisymmetricMLP(input_dim=6, hidden_dims=(16, 8), seed=7)
        rng = np.random.default_rng(99)
        x = rng.normal(0.0, 2.0, size=(32, 6))

        logits_pos = mlp.forward_logits(x)
        logits_neg = mlp.forward_logits(-x)
        np.testing.assert_allclose(logits_neg, -logits_pos, atol=1e-12)

        p_pos = mlp.predict_proba(x)
        p_neg = mlp.predict_proba(-x)
        np.testing.assert_allclose(p_neg, 1.0 - p_pos, atol=1e-12)

        p_zero = mlp.predict_proba(np.zeros((1, 6), dtype=np.float64))
        np.testing.assert_allclose(p_zero, [0.5], atol=1e-12)

    def test_battle_group_split_disjoint_and_deterministic(self) -> None:
        battles = [f"b-{i // 3}" for i in range(30)]
        s1 = mechcore.split_by_battle(battles, seed=42)
        s2 = mechcore.split_by_battle(battles, seed=42)

        for key in ("train", "val", "test"):
            np.testing.assert_array_equal(s1[key], s2[key])
            self.assertGreater(len(s1[key]), 0)

        b_tr = {battles[i] for i in s1["train"]}
        b_va = {battles[i] for i in s1["val"]}
        b_te = {battles[i] for i in s1["test"]}
        self.assertTrue(b_tr.isdisjoint(b_va))
        self.assertTrue(b_tr.isdisjoint(b_te))
        self.assertTrue(b_va.isdisjoint(b_te))
        self.assertEqual(len(b_tr) + len(b_va) + len(b_te), 10)

        with self.assertRaises(ValueError):
            mechcore.split_by_battle(["b-0", "b-0", "b-1"], seed=42)

    def test_train_only_rms_scaling_no_leakage(self) -> None:
        x_train = np.array([[3.0, 0.0], [-4.0, 0.0]], dtype=np.float64)
        scale = mechcore.fit_rms_scaler(x_train)
        # rms([3, -4]) = sqrt((9 + 16)/2) = sqrt(12.5); zero column -> 1.0
        np.testing.assert_allclose(scale, [math.sqrt(12.5), 1.0], atol=1e-12)

        # Scaling preserves antisymmetry: (-x)/scale == -(x/scale)
        x_test = np.array([[1000.0, 500.0]], dtype=np.float64)
        np.testing.assert_allclose(
            mechcore.apply_rms_scaler(-x_test, scale),
            -mechcore.apply_rms_scaler(x_test, scale),
            atol=1e-12,
        )

    def test_schema_validation_rejects_bad_rows(self) -> None:
        valid_row = {
            "schema": 1,
            "index": 0,
            "battle": "b-0",
            "round": 1,
            "build": "2386",
            "features": [0.5, -0.5],
            "damage": [100.0, 200.0],
            "winner": 1,
        }
        bad_cases = [
            {**valid_row, "schema": 2},
            {**valid_row, "build": "2340"},
            {**valid_row, "winner": 2},
            {**valid_row, "winner": True},
            {**valid_row, "battle": ""},
            {**valid_row, "damage": [100.0]},
            {**valid_row, "features": []},
        ]
        with tempfile.TemporaryDirectory() as tmp:
            for i, bad in enumerate(bad_cases):
                p = pathlib.Path(tmp) / f"bad_{i}.jsonl"
                p.write_text(json.dumps(bad) + "\n", encoding="utf-8")
                with self.assertRaises(ValueError):
                    mechcore.load_dataset(p)

            # Inconsistent feature length across rows.
            p_len = pathlib.Path(tmp) / "bad_len.jsonl"
            p_len.write_text(
                json.dumps(valid_row)
                + "\n"
                + json.dumps({**valid_row, "index": 1, "features": [0.1, 0.2, 0.3]})
                + "\n",
                encoding="utf-8",
            )
            with self.assertRaises(ValueError):
                mechcore.load_dataset(p_len)

    def test_cli_end_to_end_determinism_metrics_and_atomic_save(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = pathlib.Path(tmp)
            data_path = tmp_dir / "mechcore.jsonl.gz"
            out_a = tmp_dir / "nested" / "model_a.json"
            out_b = tmp_dir / "nested" / "model_b.json"
            _write_synthetic_jsonl(
                data_path,
                num_battles=40,
                rounds_per_battle=5,
                feature_dim=6,
                seed=7,
                gzip_output=True,
            )

            buf_a = io.StringIO()
            with redirect_stdout(buf_a):
                rc_a = mechcore.main(
                    [
                        "--input",
                        str(data_path),
                        "--out",
                        str(out_a),
                        "--seed",
                        "42",
                        "--hidden",
                        "16,8",
                        "--epochs",
                        "80",
                        "--max-seconds",
                        "10",
                    ]
                )
            self.assertEqual(rc_a, 0)

            buf_b = io.StringIO()
            with redirect_stdout(buf_b):
                rc_b = mechcore.main(
                    [
                        "--input",
                        str(data_path),
                        "--out",
                        str(out_b),
                        "--seed",
                        "42",
                        "--hidden",
                        "16,8",
                        "--epochs",
                        "80",
                        "--max-seconds",
                        "10",
                    ]
                )
            self.assertEqual(rc_b, 0)

            # Bit-for-bit deterministic saved model + metrics.
            raw_a = out_a.read_text(encoding="utf-8")
            raw_b = out_b.read_text(encoding="utf-8")
            self.assertEqual(raw_a, raw_b)

            # No leftover temp files in output directory.
            leftover = list(out_a.parent.glob("*.tmp"))
            self.assertEqual(leftover, [])

            # No raw battle IDs leaked.
            self.assertNotIn("anon-battle-", raw_a)

            artifact = json.loads(raw_a)
            self.assertEqual(artifact["schema"], mechcore.MODEL_SCHEMA)
            self.assertTrue(artifact["research_only"])
            self.assertEqual(artifact["build"], "2386")
            self.assertTrue(artifact["model"]["antisymmetric"])
            self.assertLess(artifact["model"]["max_antisymmetry_error"], 1e-12)

            # Held-out MLP beats constant 0.5 baseline on accuracy, Brier, and log_loss.
            test_m = artifact["metrics"]["test"]
            local = artifact["metrics"]["test_by_source"]["local"]
            self.assertEqual(local["mlp"], test_m["mlp"])
            self.assertEqual(local["battles"], artifact["dataset"]["split_battles"]["test"])
            mlp_m = test_m["mlp"]
            const_m = test_m["baseline_constant_0.5"]
            self.assertGreater(mlp_m["accuracy"], const_m["accuracy"])
            self.assertLess(mlp_m["brier"], const_m["brier"])
            self.assertLess(mlp_m["log_loss"], const_m["log_loss"])
            self.assertGreaterEqual(mlp_m["ece"], 0.0)
            self.assertLessEqual(mlp_m["ece"], 1.0)
            self.assertGreater(len(mlp_m["calibration_bins"]), 0)

            # Reloaded MLP reproduces exact antisymmetry.
            reloaded = mechcore.AntisymmetricMLP.from_dict(artifact["model"])
            probe = np.array([[0.4, -0.8, 1.2, -0.3, 0.5, -0.1]], dtype=np.float64)
            np.testing.assert_allclose(
                reloaded.predict_proba(-probe),
                1.0 - reloaded.predict_proba(probe),
                atol=1e-12,
            )

    def test_bounded_runtime_time_budget(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            data_path = pathlib.Path(tmp) / "small.jsonl"
            _write_synthetic_jsonl(data_path, num_battles=12, rounds_per_battle=3, seed=5)
            artifact = mechcore.train_surrogate(
                data_path,
                seed=42,
                hidden_dims=(8,),
                epochs=500,
                max_seconds=0.0,
            )
            self.assertEqual(artifact["training"]["stopped_reason"], "time_budget")
            self.assertEqual(artifact["training"]["epochs_run"], 1)


if __name__ == "__main__":
    unittest.main()
