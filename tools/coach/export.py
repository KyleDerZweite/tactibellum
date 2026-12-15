#!/usr/bin/env python3
"""Export compact production purchase model artifacts from tools/coach/model.json.

Derives deterministic runtime artifacts under models/purchase/v1/:
  - model.json:    ONLY policy, opponent, and contextual.{policy,opponent}
                   as consumed by the Rust coaching inference crate.
  - manifest.json: build version, feature version, and SHA-256 checksum.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import pathlib
from typing import Any

DEFAULT_INPUT = pathlib.Path("tools/coach/model.json")
DEFAULT_OUTPUT_DIR = pathlib.Path("models/purchase/v1")

FEATURE_VERSION = 1
EXPECTED_FEATURES = [
    "round_early",
    "round_mid",
    "round_late",
    "actor_has_unit",
    "other_has_unit",
    "is_unlocked",
    "hp_diff_norm",
]


def _validate_prior_table(name: str, table: Any) -> dict[str, float]:
    if not isinstance(table, dict) or not table:
        raise ValueError(f"{name} must be a non-empty object")
    out: dict[str, float] = {}
    for uid in sorted(table.keys()):
        if not isinstance(uid, str) or not uid.isdigit():
            raise ValueError(f"Invalid unit ID in {name}: {uid!r}")
        val = table[uid]
        if isinstance(val, bool) or not isinstance(val, (int, float)):
            raise ValueError(f"Non-numeric prior for {name}[{uid}]: {val!r}")
        fval = float(val)
        if not math.isfinite(fval) or not (0.0 <= fval <= 1.0):
            raise ValueError(f"Out-of-range prior for {name}[{uid}]: {fval!r}")
        out[uid] = fval
    return out


def _validate_logistic_table(name: str, table: Any) -> dict[str, dict[str, Any]]:
    if not isinstance(table, dict) or not table:
        raise ValueError(f"{name} must be a non-empty object")
    expected_len = len(EXPECTED_FEATURES)
    out: dict[str, dict[str, Any]] = {}
    for uid in sorted(table.keys()):
        if not isinstance(uid, str) or not uid.isdigit():
            raise ValueError(f"Invalid unit ID in {name}: {uid!r}")
        entry = table[uid]
        if not isinstance(entry, dict):
            raise ValueError(f"Expected object for {name}[{uid}]")
        weights = entry.get("weights")
        bias = entry.get("bias")
        if not isinstance(weights, list) or len(weights) != expected_len:
            raise ValueError(
                f"{name}[{uid}].weights must be a list of length {expected_len}"
            )
        clean_weights: list[float] = []
        for idx, w in enumerate(weights):
            if isinstance(w, bool) or not isinstance(w, (int, float)):
                raise ValueError(f"Non-numeric weight at {name}[{uid}][{idx}]")
            fw = float(w)
            if not math.isfinite(fw):
                raise ValueError(f"Non-finite weight at {name}[{uid}][{idx}]")
            clean_weights.append(fw)
        if isinstance(bias, bool) or not isinstance(bias, (int, float)):
            raise ValueError(f"Non-numeric bias for {name}[{uid}]")
        fbias = float(bias)
        if not math.isfinite(fbias):
            raise ValueError(f"Non-finite bias for {name}[{uid}]")
        out[uid] = {
            "weights": clean_weights,
            "bias": fbias,
        }
    return out


def build_production_model(source: dict[str, Any]) -> tuple[dict[str, Any], str]:
    """Validate and extract the compact runtime model from the offline report."""
    build = str(source.get("build", "")).strip()
    if not build:
        raise ValueError("Source model.json is missing 'build'")

    contextual = source.get("contextual")
    if not isinstance(contextual, dict):
        raise ValueError("Source model.json is missing 'contextual' object")

    feature_names = contextual.get("feature_names")
    if feature_names != EXPECTED_FEATURES:
        raise ValueError(
            f"Unexpected contextual.feature_names: {feature_names!r} != {EXPECTED_FEATURES!r}"
        )

    compact = {
        "policy": _validate_prior_table("policy", source.get("policy")),
        "opponent": _validate_prior_table("opponent", source.get("opponent")),
        "contextual": {
            "policy": _validate_logistic_table(
                "contextual.policy", contextual.get("policy")
            ),
            "opponent": _validate_logistic_table(
                "contextual.opponent", contextual.get("opponent")
            ),
        },
    }
    return compact, build


def serialize_compact_model(model: dict[str, Any]) -> bytes:
    """Serialize the production model as compact, deterministic UTF-8 JSON."""
    text = json.dumps(
        model,
        sort_keys=True,
        separators=(",", ":"),
        allow_nan=False,
    )
    return (text + "\n").encode("utf-8")


def build_manifest(build: str, model_bytes: bytes) -> dict[str, Any]:
    """Build the manifest describing the exported production model."""
    return {
        "artifact": "model.json",
        "build": build,
        "bytes": len(model_bytes),
        "feature_version": FEATURE_VERSION,
        "features": list(EXPECTED_FEATURES),
        "model": "purchase",
        "sha256": hashlib.sha256(model_bytes).hexdigest(),
        "version": "v1",
    }


def export_model(
    input_path: pathlib.Path = DEFAULT_INPUT,
    output_dir: pathlib.Path = DEFAULT_OUTPUT_DIR,
) -> tuple[pathlib.Path, pathlib.Path]:
    """Export models/purchase/v1/model.json and manifest.json from offline report."""
    source = json.loads(input_path.read_text(encoding="utf-8"))
    compact, build = build_production_model(source)
    model_bytes = serialize_compact_model(compact)
    manifest = build_manifest(build, model_bytes)
    manifest_text = json.dumps(manifest, indent=2, sort_keys=True, allow_nan=False) + "\n"

    output_dir.mkdir(parents=True, exist_ok=True)
    model_path = output_dir / "model.json"
    manifest_path = output_dir / "manifest.json"
    model_path.write_bytes(model_bytes)
    manifest_path.write_text(manifest_text, encoding="utf-8")
    return model_path, manifest_path


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Export compact production purchase model and manifest."
    )
    parser.add_argument(
        "--input",
        type=pathlib.Path,
        default=DEFAULT_INPUT,
        help=f"Source offline report JSON (default: {DEFAULT_INPUT})",
    )
    parser.add_argument(
        "--output-dir",
        type=pathlib.Path,
        default=DEFAULT_OUTPUT_DIR,
        help=f"Output directory for model.json and manifest.json (default: {DEFAULT_OUTPUT_DIR})",
    )
    args = parser.parse_args(argv)
    model_path, manifest_path = export_model(args.input, args.output_dir)
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    print(
        f"Exported {model_path} ({manifest['bytes']} bytes, "
        f"build={manifest['build']}, feature_version={manifest['feature_version']}, "
        f"sha256={manifest['sha256'][:12]}...)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
