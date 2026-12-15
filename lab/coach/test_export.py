#!/usr/bin/env python3
"""Export contract and inference parity tests for models/purchase/v1/."""

from __future__ import annotations

import hashlib
import json
import math
import pathlib
import tempfile
import unittest
from typing import Any

from lab.coach import export

SOURCE_MODEL_PATH = pathlib.Path("lab/coach/model.json")
PROD_DIR = pathlib.Path("models/purchase/v1")
PROD_MODEL_PATH = PROD_DIR / "model.json"
PROD_MANIFEST_PATH = PROD_DIR / "manifest.json"


def rust_likelihood(
    artifact: dict[str, Any],
    head: str,
    unit_id: str,
    round_number: int,
    own_unit_count: int,
    foe_unit_count: int,
    unlocked: bool,
    own_hp: int | None,
    foe_hp: int | None,
) -> float:
    """Mirror crates/coach/inference/src/lib.rs likelihood calculation."""
    models = artifact["contextual"][head]
    priors = artifact[head]
    model = models.get(unit_id)
    if model is not None and own_hp is not None and foe_hp is not None:
        features = [
            1.0 if round_number <= 3 else 0.0,
            1.0 if 4 <= round_number <= 6 else 0.0,
            1.0 if round_number >= 7 else 0.0,
            min(own_unit_count, 4) / 4.0,
            min(foe_unit_count, 4) / 4.0,
            1.0 if unlocked else 0.0,
            (float(own_hp) - float(foe_hp)) / 2000.0,
        ]
        logit = model["bias"] + sum(w * x for w, x in zip(model["weights"], features))
        return 1.0 / (1.0 + math.exp(-logit))
    return float(priors.get(unit_id, 0.0))


class TestProductionExport(unittest.TestCase):
    def test_deterministic_export_matches_checked_in_artifacts(self) -> None:
        self.assertTrue(PROD_MODEL_PATH.exists(), "Run lab/coach/export.py first")
        self.assertTrue(PROD_MANIFEST_PATH.exists(), "Run lab/coach/export.py first")

        with tempfile.TemporaryDirectory() as tmp:
            out_dir = pathlib.Path(tmp) / "v1"
            model_path, manifest_path = export.export_model(SOURCE_MODEL_PATH, out_dir)
            self.assertEqual(
                model_path.read_bytes(),
                PROD_MODEL_PATH.read_bytes(),
                "models/purchase/v1/model.json is out of date; re-run lab/coach/export.py",
            )
            self.assertEqual(
                manifest_path.read_bytes(),
                PROD_MANIFEST_PATH.read_bytes(),
                "models/purchase/v1/manifest.json is out of date; re-run lab/coach/export.py",
            )

    def test_compact_model_schema_only_consumed_fields(self) -> None:
        raw_bytes = PROD_MODEL_PATH.read_bytes()
        raw_text = raw_bytes.decode("utf-8")
        # Compact single-line JSON with trailing newline.
        self.assertTrue(raw_text.endswith("\n"))
        self.assertEqual(raw_text.count("\n"), 1)

        data = json.loads(raw_text)
        self.assertEqual(set(data.keys()), {"policy", "opponent", "contextual"})
        self.assertEqual(set(data["contextual"].keys()), {"policy", "opponent"})

        for head in ("policy", "opponent"):
            priors = data[head]
            self.assertIsInstance(priors, dict)
            self.assertGreater(len(priors), 0)
            for uid, prob in priors.items():
                self.assertIsInstance(uid, str)
                self.assertTrue(uid.isdigit())
                self.assertIsInstance(prob, (int, float))
                self.assertTrue(math.isfinite(prob))
                self.assertGreaterEqual(prob, 0.0)
                self.assertLessEqual(prob, 1.0)

            models = data["contextual"][head]
            self.assertIsInstance(models, dict)
            self.assertGreater(len(models), 0)
            for uid, entry in models.items():
                self.assertIsInstance(uid, str)
                self.assertTrue(uid.isdigit())
                self.assertEqual(set(entry.keys()), {"weights", "bias"})
                self.assertEqual(len(entry["weights"]), 7)
                for w in entry["weights"]:
                    self.assertTrue(math.isfinite(w))
                self.assertTrue(math.isfinite(entry["bias"]))

        for forbidden in ("battle_id", "player_name", "user_id", "steam_id"):
            self.assertNotIn(forbidden, raw_text.lower())

    def test_manifest_metadata_and_checksum(self) -> None:
        manifest = json.loads(PROD_MANIFEST_PATH.read_text(encoding="utf-8"))
        model_bytes = PROD_MODEL_PATH.read_bytes()

        self.assertEqual(manifest["model"], "purchase")
        self.assertEqual(manifest["version"], "v1")
        self.assertEqual(manifest["artifact"], "model.json")
        self.assertEqual(manifest["build"], "2386")
        self.assertEqual(manifest["feature_version"], export.FEATURE_VERSION)
        self.assertEqual(manifest["features"], export.EXPECTED_FEATURES)
        self.assertEqual(manifest["bytes"], len(model_bytes))
        self.assertEqual(manifest["sha256"], hashlib.sha256(model_bytes).hexdigest())

    def test_parameter_and_inference_parity_with_offline_report(self) -> None:
        source = json.loads(SOURCE_MODEL_PATH.read_text(encoding="utf-8"))
        prod = json.loads(PROD_MODEL_PATH.read_text(encoding="utf-8"))

        self.assertEqual(prod["policy"], source["policy"])
        self.assertEqual(prod["opponent"], source["opponent"])
        self.assertEqual(prod["contextual"]["policy"], source["contextual"]["policy"])
        self.assertEqual(prod["contextual"]["opponent"], source["contextual"]["opponent"])

        unit_ids = sorted(prod["policy"].keys()) + ["999999"]
        scenarios = [
            (1, 0, 0, False, 3000, 3000),
            (3, 1, 2, True, 2400, 3000),
            (5, 2, 0, True, 2800, 1500),
            (7, 5, 4, True, 900, 2100),
            (9, 0, 3, False, None, 1200),
        ]

        for head in ("policy", "opponent"):
            for uid in unit_ids:
                for scenario in scenarios:
                    expected = rust_likelihood(source, head, uid, *scenario)
                    actual = rust_likelihood(prod, head, uid, *scenario)
                    self.assertEqual(actual, expected)
                    self.assertTrue(math.isfinite(actual))
                    self.assertGreaterEqual(actual, 0.0)
                    self.assertLessEqual(actual, 1.0)

    def test_validation_rejects_unexpected_features(self) -> None:
        source = json.loads(SOURCE_MODEL_PATH.read_text(encoding="utf-8"))
        source["contextual"]["feature_names"] = ["wrong"]
        with self.assertRaises(ValueError):
            export.build_production_model(source)


if __name__ == "__main__":
    unittest.main()
