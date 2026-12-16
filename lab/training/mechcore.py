"""Research-only antisymmetric neural MLP surrogate training for Mechcore outcomes.

Trains a small bias-free tanh MLP on signed blue-minus-red features from
build-2386 Mechcore JSONL datasets with:
- Exact structural tanh antisymmetry: logit(-x) == -logit(x), p(-x) == 1 - p(x)
- Train-only zero-centered RMS scaling (preserves antisymmetry without leakage)
- Disjoint battle-group train / val / test separation
- Held-out accuracy, Brier score, log loss, and ECE calibration vs baselines
- Deterministic seeding, bounded runtime, and atomic model + metrics saving

Research only. Not used in live desktop/web inference.
"""

from __future__ import annotations

import argparse
import dataclasses
import gzip
import json
import math
import os
import pathlib
import tempfile
import time
from typing import Any, Sequence

import numpy as np

SCHEMA_VERSION = 1
TARGET_BUILD = "2386"
MODEL_SCHEMA = "mechcore-mlp-surrogate/v1"
DEFAULT_SEED = 42
DEFAULT_HIDDEN: tuple[int, ...] = (32, 16)
DEFAULT_EPOCHS = 200
DEFAULT_BATCH_SIZE = 64
DEFAULT_LR = 1e-2
DEFAULT_L2 = 1e-3
DEFAULT_PATIENCE = 25
DEFAULT_MAX_SECONDS = 30.0
DEFAULT_CALIBRATION_BINS = 10


@dataclasses.dataclass(frozen=True)
class Dataset:
    """Validated Mechcore surrogate dataset."""

    features: np.ndarray  # shape (N, D), float64
    damage: np.ndarray  # shape (N, 2), float64 [blue_taken, red_taken]
    winners: np.ndarray  # shape (N,), int8 in {-1, 0, 1}
    battles: list[str]  # length N, anonymous battle group IDs
    rounds: np.ndarray  # shape (N,), float64
    indices: np.ndarray  # shape (N,), float64


def _is_finite_number(value: Any) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(float(value))
    )


def _open_text(path: pathlib.Path):
    if path.suffix == ".gz":
        return gzip.open(path, "rt", encoding="utf-8")
    return path.open("rt", encoding="utf-8")


def load_dataset(path: pathlib.Path) -> Dataset:
    """Load and strictly validate a schema=1 build-2386 Mechcore JSONL dataset."""
    features_list: list[list[float]] = []
    damage_list: list[list[float]] = []
    winners_list: list[int] = []
    battles_list: list[str] = []
    rounds_list: list[float] = []
    indices_list: list[float] = []
    expected_dim: int | None = None

    with _open_text(path) as fh:
        for line_no, raw_line in enumerate(fh, start=1):
            line = raw_line.strip()
            if not line:
                continue
            try:
                row = json.loads(line)
            except json.JSONDecodeError as exc:
                raise ValueError(f"Line {line_no}: invalid JSON: {exc}") from exc
            if not isinstance(row, dict):
                raise ValueError(f"Line {line_no}: expected JSON object")

            schema = row.get("schema")
            if isinstance(schema, bool) or schema != SCHEMA_VERSION:
                raise ValueError(
                    f"Line {line_no}: expected schema={SCHEMA_VERSION}, got {schema!r}"
                )

            build = row.get("build")
            if build != TARGET_BUILD:
                raise ValueError(
                    f"Line {line_no}: expected build={TARGET_BUILD!r}, got {build!r}"
                )

            idx = row.get("index")
            if not _is_finite_number(idx):
                raise ValueError(f"Line {line_no}: 'index' must be a finite number")

            battle = row.get("battle")
            if not isinstance(battle, str) or not battle.strip():
                raise ValueError(
                    f"Line {line_no}: 'battle' must be a non-empty string"
                )

            rnd = row.get("round")
            if not _is_finite_number(rnd):
                raise ValueError(f"Line {line_no}: 'round' must be a finite number")

            feats = row.get("features")
            if not isinstance(feats, list) or len(feats) == 0:
                raise ValueError(
                    f"Line {line_no}: 'features' must be a non-empty list"
                )
            if expected_dim is None:
                expected_dim = len(feats)
            elif len(feats) != expected_dim:
                raise ValueError(
                    f"Line {line_no}: expected {expected_dim} features, got {len(feats)}"
                )
            parsed_feats: list[float] = []
            for j, v in enumerate(feats):
                if not _is_finite_number(v):
                    raise ValueError(
                        f"Line {line_no}: feature[{j}] is not a finite number: {v!r}"
                    )
                parsed_feats.append(float(v))

            damage = row.get("damage")
            if (
                not isinstance(damage, list)
                or len(damage) != 2
                or not _is_finite_number(damage[0])
                or not _is_finite_number(damage[1])
            ):
                raise ValueError(
                    f"Line {line_no}: 'damage' must be [blue_taken, red_taken] finite numbers"
                )

            winner = row.get("winner")
            if isinstance(winner, bool) or not isinstance(winner, int) or winner not in (-1, 0, 1):
                raise ValueError(
                    f"Line {line_no}: 'winner' must be -1, 0, or 1, got {winner!r}"
                )

            features_list.append(parsed_feats)
            damage_list.append([float(damage[0]), float(damage[1])])
            winners_list.append(winner)
            battles_list.append(battle)
            rounds_list.append(float(rnd))
            indices_list.append(float(idx))

    if not features_list:
        raise ValueError(f"Dataset at {path} contains no records")

    return Dataset(
        features=np.asarray(features_list, dtype=np.float64),
        damage=np.asarray(damage_list, dtype=np.float64),
        winners=np.asarray(winners_list, dtype=np.int8),
        battles=battles_list,
        rounds=np.asarray(rounds_list, dtype=np.float64),
        indices=np.asarray(indices_list, dtype=np.float64),
    )


def split_by_battle(
    battles: Sequence[str],
    *,
    seed: int = DEFAULT_SEED,
    val_frac: float = 0.15,
    test_frac: float = 0.15,
) -> dict[str, np.ndarray]:
    """Deterministically partition row indices into disjoint battle-group splits."""
    unique_battles = sorted(set(battles))
    n_battles = len(unique_battles)
    if n_battles < 3:
        raise ValueError(
            f"Need at least 3 distinct battles for train/val/test split, got {n_battles}"
        )

    rng = np.random.default_rng(seed)
    perm = rng.permutation(n_battles)
    shuffled = [unique_battles[i] for i in perm]

    n_test = max(1, int(round(n_battles * test_frac)))
    n_val = max(1, int(round(n_battles * val_frac)))
    while n_test + n_val >= n_battles:
        if n_test >= n_val and n_test > 1:
            n_test -= 1
        elif n_val > 1:
            n_val -= 1
        else:
            break
    n_train = n_battles - n_val - n_test

    train_battles = set(shuffled[:n_train])
    val_battles = set(shuffled[n_train : n_train + n_val])
    test_battles = set(shuffled[n_train + n_val :])

    train_idx = np.asarray(
        [i for i, b in enumerate(battles) if b in train_battles], dtype=np.int64
    )
    val_idx = np.asarray(
        [i for i, b in enumerate(battles) if b in val_battles], dtype=np.int64
    )
    test_idx = np.asarray(
        [i for i, b in enumerate(battles) if b in test_battles], dtype=np.int64
    )
    return {"train": train_idx, "val": val_idx, "test": test_idx}


def fit_rms_scaler(x_train: np.ndarray, eps: float = 1e-8) -> np.ndarray:
    """Fit train-only zero-centered RMS scale to preserve x -> -x antisymmetry."""
    if x_train.ndim != 2 or x_train.shape[0] == 0:
        raise ValueError("x_train must be a non-empty 2D array")
    rms = np.sqrt(np.mean(x_train * x_train, axis=0))
    return np.where(rms >= eps, rms, 1.0)


def apply_rms_scaler(x: np.ndarray, scale: np.ndarray) -> np.ndarray:
    """Scale features by dividing by train-only RMS scale."""
    return x / scale


def sigmoid(z: np.ndarray) -> np.ndarray:
    """Numerically stable sigmoid."""
    z_clipped = np.clip(z, -60.0, 60.0)
    return 1.0 / (1.0 + np.exp(-z_clipped))


def bce_with_logits(logits: np.ndarray, targets: np.ndarray) -> float:
    """Mean binary cross-entropy loss from logits for soft targets in [0, 1]."""
    # softplus(z) - y * z = max(z, 0) + log1p(exp(-|z|)) - y * z
    loss = np.maximum(logits, 0.0) + np.log1p(np.exp(-np.abs(logits))) - targets * logits
    return float(np.mean(loss))


class AntisymmetricMLP:
    """Bias-free tanh MLP satisfying f(-x) = -f(x) identically.

    Because tanh is odd and every linear map has zero bias:
      h_1 = tanh(x @ W_0)
      ...
      logits = (h_k @ W_k).ravel()
    satisfies logits(-x) == -logits(x) and sigmoid(logits(-x)) == 1 - sigmoid(logits(x)).
    """

    def __init__(
        self,
        input_dim: int,
        hidden_dims: Sequence[int] = DEFAULT_HIDDEN,
        *,
        seed: int = DEFAULT_SEED,
        weights: list[np.ndarray] | None = None,
    ) -> None:
        self.input_dim = int(input_dim)
        self.hidden_dims = tuple(int(h) for h in hidden_dims)
        if any(h <= 0 for h in self.hidden_dims):
            raise ValueError(f"hidden_dims must be positive, got {self.hidden_dims}")

        dims = [self.input_dim, *self.hidden_dims, 1]
        if weights is not None:
            if len(weights) != len(dims) - 1:
                raise ValueError("weights length mismatch with layer dimensions")
            self.weights = [np.asarray(w, dtype=np.float64).copy() for w in weights]
            for idx, (w, d_in, d_out) in enumerate(zip(self.weights, dims[:-1], dims[1:])):
                if w.shape != (d_in, d_out):
                    raise ValueError(
                        f"weight[{idx}] shape {w.shape} != expected {(d_in, d_out)}"
                    )
        else:
            rng = np.random.default_rng(seed)
            self.weights = []
            for d_in, d_out in zip(dims[:-1], dims[1:]):
                # Xavier/Glorot uniform initialization for tanh layers.
                limit = math.sqrt(6.0 / (d_in + d_out))
                self.weights.append(
                    rng.uniform(-limit, limit, size=(d_in, d_out)).astype(np.float64)
                )

    def copy_weights(self) -> list[np.ndarray]:
        return [w.copy() for w in self.weights]

    def set_weights(self, weights: list[np.ndarray]) -> None:
        self.weights = [w.copy() for w in weights]

    def forward_logits(self, x: np.ndarray) -> np.ndarray:
        h = np.asarray(x, dtype=np.float64)
        for w in self.weights[:-1]:
            h = np.tanh(h @ w)
        return (h @ self.weights[-1]).ravel()

    def predict_proba(self, x: np.ndarray) -> np.ndarray:
        return sigmoid(self.forward_logits(x))

    def _forward_cache(self, x: np.ndarray) -> tuple[list[np.ndarray], np.ndarray]:
        activations = [x]
        h = x
        for w in self.weights[:-1]:
            h = np.tanh(h @ w)
            activations.append(h)
        logits = (h @ self.weights[-1]).ravel()
        return activations, logits

    def fit(
        self,
        x_train: np.ndarray,
        y_train: np.ndarray,
        x_val: np.ndarray,
        y_val: np.ndarray,
        *,
        epochs: int = DEFAULT_EPOCHS,
        batch_size: int = DEFAULT_BATCH_SIZE,
        lr: float = DEFAULT_LR,
        l2: float = DEFAULT_L2,
        patience: int = DEFAULT_PATIENCE,
        max_seconds: float = DEFAULT_MAX_SECONDS,
        seed: int = DEFAULT_SEED,
    ) -> dict[str, Any]:
        """Train with mini-batch Adam, L2 decay, early stopping, and time budget."""
        n_train = x_train.shape[0]
        if n_train == 0:
            raise ValueError("Empty training set")
        eff_batch = max(1, min(int(batch_size), n_train))
        rng = np.random.default_rng(seed + 10007)

        # Adam state.
        m_state = [np.zeros_like(w) for w in self.weights]
        v_state = [np.zeros_like(w) for w in self.weights]
        beta1 = 0.9
        beta2 = 0.999
        eps = 1e-8
        step = 0

        best_val_loss = bce_with_logits(self.forward_logits(x_val), y_val)
        best_weights = self.copy_weights()
        best_epoch = 0
        no_improve = 0
        epochs_run = 0
        stopped_reason = "max_epochs"
        start_time = time.monotonic()

        for epoch in range(1, max(1, int(epochs)) + 1):
            order = rng.permutation(n_train)
            for start in range(0, n_train, eff_batch):
                idx = order[start : start + eff_batch]
                xb = x_train[idx]
                yb = y_train[idx]
                bs = float(xb.shape[0])

                activations, logits = self._forward_cache(xb)
                # d(BCE)/d(logits) = (sigmoid(logits) - y) / batch_size
                delta = ((sigmoid(logits) - yb) / bs)[:, None]

                grads: list[np.ndarray] = [np.empty_like(w) for w in self.weights]
                for layer_idx in range(len(self.weights) - 1, -1, -1):
                    h_prev = activations[layer_idx]
                    grads[layer_idx] = (h_prev.T @ delta) + l2 * self.weights[layer_idx]
                    if layer_idx > 0:
                        # Backprop through tanh: d/dz tanh(z) = 1 - h^2
                        delta = (delta @ self.weights[layer_idx].T) * (
                            1.0 - activations[layer_idx] * activations[layer_idx]
                        )

                step += 1
                bc1 = 1.0 - beta1**step
                bc2 = 1.0 - beta2**step
                for i in range(len(self.weights)):
                    m_state[i] = beta1 * m_state[i] + (1.0 - beta1) * grads[i]
                    v_state[i] = beta2 * v_state[i] + (1.0 - beta2) * (grads[i] * grads[i])
                    m_hat = m_state[i] / bc1
                    v_hat = v_state[i] / bc2
                    self.weights[i] -= lr * m_hat / (np.sqrt(v_hat) + eps)

            epochs_run = epoch
            val_loss = bce_with_logits(self.forward_logits(x_val), y_val)
            if val_loss < best_val_loss - 1e-7:
                best_val_loss = val_loss
                best_weights = self.copy_weights()
                best_epoch = epoch
                no_improve = 0
            else:
                no_improve += 1

            elapsed = time.monotonic() - start_time
            if no_improve >= patience:
                stopped_reason = "early_stopping"
                break
            if elapsed >= max_seconds:
                stopped_reason = "time_budget"
                break

        self.set_weights(best_weights)
        return {
            "epochs_run": epochs_run,
            "best_epoch": best_epoch,
            "best_val_log_loss": round(best_val_loss, 6),
            "stopped_reason": stopped_reason,
            "max_seconds": float(max_seconds),
        }

    def to_dict(self) -> dict[str, Any]:
        return {
            "architecture": "bias_free_tanh_mlp",
            "antisymmetric": True,
            "activation": "tanh",
            "input_dim": self.input_dim,
            "hidden_dims": list(self.hidden_dims),
            "weights": [w.tolist() for w in self.weights],
        }

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> AntisymmetricMLP:
        return cls(
            input_dim=int(data["input_dim"]),
            hidden_dims=tuple(int(h) for h in data["hidden_dims"]),
            weights=[np.asarray(w, dtype=np.float64) for w in data["weights"]],
        )


def fit_antisymmetric_linear(
    x_train: np.ndarray,
    y_train: np.ndarray,
    x_val: np.ndarray,
    y_val: np.ndarray,
    *,
    l2_grid: Sequence[float] = (1e-4, 1e-3, 1e-2, 1e-1, 1.0),
    epochs: int = 200,
    lr: float = 0.1,
) -> tuple[np.ndarray, float]:
    """Fit a bias-free L2 logistic regression baseline (also antisymmetric)."""
    d = x_train.shape[1]
    n = float(x_train.shape[0])
    best_w = np.zeros(d, dtype=np.float64)
    best_l2 = float(l2_grid[0])
    best_val_loss = float("inf")

    for l2 in l2_grid:
        w = np.zeros(d, dtype=np.float64)
        for _ in range(epochs):
            logits = x_train @ w
            probs = sigmoid(logits)
            grad = (x_train.T @ (probs - y_train)) / n + l2 * w
            w -= lr * grad
        val_loss = bce_with_logits(x_val @ w, y_val)
        if val_loss < best_val_loss:
            best_val_loss = val_loss
            best_l2 = float(l2)
            best_w = w.copy()
    return best_w, best_l2


def evaluate_predictions(
    probs: np.ndarray,
    winners: np.ndarray,
    *,
    n_bins: int = DEFAULT_CALIBRATION_BINS,
) -> dict[str, Any]:
    """Compute accuracy (decisive), Brier score, log loss, and ECE calibration."""
    p = np.clip(np.asarray(probs, dtype=np.float64), 1e-7, 1.0 - 1e-7)
    w = np.asarray(winners, dtype=np.int8)
    y = 0.5 * (w.astype(np.float64) + 1.0)
    n = int(len(w))
    if n == 0:
        return {
            "n": 0,
            "n_decisive": 0,
            "accuracy": 0.0,
            "brier": 0.0,
            "log_loss": 0.0,
            "ece": 0.0,
            "calibration_bins": [],
        }

    decisive_mask = w != 0
    n_decisive = int(np.sum(decisive_mask))
    if n_decisive > 0:
        pred_blue = p[decisive_mask] >= 0.5
        true_blue = w[decisive_mask] == 1
        accuracy = float(np.mean(pred_blue == true_blue))
    else:
        accuracy = 0.0

    brier = float(np.mean((p - y) ** 2))
    log_loss = float(-np.mean(y * np.log(p) + (1.0 - y) * np.log(1.0 - p)))

    # Expected Calibration Error (ECE) over uniform [0, 1] bins.
    edges = np.linspace(0.0, 1.0, n_bins + 1)
    ece = 0.0
    bins_summary: list[dict[str, Any]] = []
    for b_idx in range(n_bins):
        low = float(edges[b_idx])
        high = float(edges[b_idx + 1])
        if b_idx == n_bins - 1:
            mask = (p >= low) & (p <= high)
        else:
            mask = (p >= low) & (p < high)
        cnt = int(np.sum(mask))
        if cnt > 0:
            avg_pred = float(np.mean(p[mask]))
            avg_out = float(np.mean(y[mask]))
            ece += (cnt / n) * abs(avg_pred - avg_out)
            bins_summary.append(
                {
                    "bin_low": round(low, 4),
                    "bin_high": round(high, 4),
                    "count": cnt,
                    "avg_pred": round(avg_pred, 6),
                    "avg_outcome": round(avg_out, 6),
                }
            )

    return {
        "n": n,
        "n_decisive": n_decisive,
        "accuracy": round(accuracy, 6),
        "brier": round(brier, 6),
        "log_loss": round(log_loss, 6),
        "ece": round(ece, 6),
        "calibration_bins": bins_summary,
    }


def _metric_delta(model_m: dict[str, Any], base_m: dict[str, Any]) -> dict[str, float]:
    return {
        "accuracy_delta": round(model_m["accuracy"] - base_m["accuracy"], 6),
        "brier_delta": round(model_m["brier"] - base_m["brier"], 6),
        "log_loss_delta": round(model_m["log_loss"] - base_m["log_loss"], 6),
        "ece_delta": round(model_m["ece"] - base_m["ece"], 6),
    }


def atomic_write_json(path: pathlib.Path, payload: dict[str, Any]) -> None:
    """Atomically write JSON payload to path via temp file + fsync + os.replace."""
    path.parent.mkdir(parents=True, exist_ok=True)
    serialized = json.dumps(payload, indent=2, sort_keys=True, allow_nan=False) + "\n"
    fd, tmp_name = tempfile.mkstemp(
        prefix=f".{path.name}.", suffix=".tmp", dir=str(path.parent)
    )
    tmp_path = pathlib.Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(serialized)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_path, path)
    except Exception:
        try:
            tmp_path.unlink(missing_ok=True)
        except OSError:
            pass
        raise


def train_surrogate(
    input_path: pathlib.Path,
    *,
    seed: int = DEFAULT_SEED,
    hidden_dims: Sequence[int] = DEFAULT_HIDDEN,
    epochs: int = DEFAULT_EPOCHS,
    batch_size: int = DEFAULT_BATCH_SIZE,
    lr: float = DEFAULT_LR,
    l2: float = DEFAULT_L2,
    patience: int = DEFAULT_PATIENCE,
    max_seconds: float = DEFAULT_MAX_SECONDS,
) -> dict[str, Any]:
    """Train antisymmetric tanh MLP surrogate and evaluate held-out metrics vs baselines."""
    dataset = load_dataset(pathlib.Path(input_path))
    splits = split_by_battle(dataset.battles, seed=seed)

    tr_idx = splits["train"]
    va_idx = splits["val"]
    te_idx = splits["test"]

    # Train-only zero-centered RMS scaling (preserves x -> -x antisymmetry).
    scale = fit_rms_scaler(dataset.features[tr_idx])
    x_tr = apply_rms_scaler(dataset.features[tr_idx], scale)
    x_va = apply_rms_scaler(dataset.features[va_idx], scale)
    x_te = apply_rms_scaler(dataset.features[te_idx], scale)

    y_all = 0.5 * (dataset.winners.astype(np.float64) + 1.0)
    y_tr = y_all[tr_idx]
    y_va = y_all[va_idx]

    mlp = AntisymmetricMLP(
        input_dim=dataset.features.shape[1],
        hidden_dims=hidden_dims,
        seed=seed,
    )
    train_info = mlp.fit(
        x_tr,
        y_tr,
        x_va,
        y_va,
        epochs=epochs,
        batch_size=batch_size,
        lr=lr,
        l2=l2,
        patience=patience,
        max_seconds=max_seconds,
        seed=seed,
    )

    # Baselines on the exact same held-out test split.
    lin_w, lin_l2 = fit_antisymmetric_linear(x_tr, y_tr, x_va, y_va)
    const_probs_te = np.full(len(te_idx), 0.5, dtype=np.float64)
    lin_probs_te = sigmoid(x_te @ lin_w)

    mlp_probs_tr = mlp.predict_proba(x_tr)
    mlp_probs_va = mlp.predict_proba(x_va)
    mlp_probs_te = mlp.predict_proba(x_te)

    # Verify structural antisymmetry on held-out test set.
    max_antisym_err = float(
        np.max(np.abs(mlp.forward_logits(-x_te) + mlp.forward_logits(x_te)))
    )

    test_mlp = evaluate_predictions(mlp_probs_te, dataset.winners[te_idx])
    test_const = evaluate_predictions(const_probs_te, dataset.winners[te_idx])
    test_lin = evaluate_predictions(lin_probs_te, dataset.winners[te_idx])

    # Local boards have far more variants per battle than tournament boards.
    # Only report known public groups, never user-provided identifiers.
    by_source = {}
    for source in ("local", "tournament"):
        mask = np.array([dataset.battles[i].startswith(source + "-") for i in te_idx])
        if mask.any():
            subset = te_idx[mask]
            by_source[source] = {
                "battles": len({dataset.battles[i] for i in subset}),
                "mlp": evaluate_predictions(mlp_probs_te[mask], dataset.winners[subset]),
                "baseline_linear": evaluate_predictions(lin_probs_te[mask], dataset.winners[subset]),
            }

    split_battles = {
        name: len({dataset.battles[i] for i in idxs})
        for name, idxs in splits.items()
    }

    return {
        "schema": MODEL_SCHEMA,
        "research_only": True,
        "input_schema": SCHEMA_VERSION,
        "build": TARGET_BUILD,
        "seed": int(seed),
        "dataset": {
            "total_rows": int(dataset.features.shape[0]),
            "feature_dim": int(dataset.features.shape[1]),
            "total_battles": len(set(dataset.battles)),
            "split_battles": split_battles,
            "split_rows": {k: int(len(v)) for k, v in splits.items()},
        },
        "model": {
            **mlp.to_dict(),
            "scaling": {
                "method": "train_only_rms_zero_centered",
                "scale": scale.tolist(),
            },
            "max_antisymmetry_error": max_antisym_err,
        },
        "training": {
            **train_info,
            "batch_size": int(batch_size),
            "lr": float(lr),
            "l2": float(l2),
            "patience": int(patience),
        },
        "metrics": {
            "train": evaluate_predictions(mlp_probs_tr, dataset.winners[tr_idx]),
            "val": evaluate_predictions(mlp_probs_va, dataset.winners[va_idx]),
            "test_by_source": by_source,
            "test": {
                "mlp": test_mlp,
                "baseline_constant_0.5": test_const,
                "baseline_linear": {**test_lin, "l2": lin_l2},
            },
            "vs_baseline": {
                "vs_constant_0.5": _metric_delta(test_mlp, test_const),
                "vs_linear": _metric_delta(test_mlp, test_lin),
            },
        },
    }


def _parse_hidden(raw: str) -> tuple[int, ...]:
    parts = [p.strip() for p in raw.split(",") if p.strip()]
    if not parts:
        raise argparse.ArgumentTypeError("hidden must be a comma-separated list of positive ints")
    dims = tuple(int(p) for p in parts)
    if any(d <= 0 for d in dims):
        raise argparse.ArgumentTypeError("all hidden layer sizes must be positive")
    return dims


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Train research-only antisymmetric tanh MLP surrogate for Mechcore."
    )
    parser.add_argument("--input", type=pathlib.Path, required=True, help="Input JSONL(.gz) dataset path")
    parser.add_argument("--out", type=pathlib.Path, required=True, help="Output JSON path for model + metrics")
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED, help="Deterministic RNG seed")
    parser.add_argument("--hidden", type=_parse_hidden, default=DEFAULT_HIDDEN, help="Comma-separated hidden widths")
    parser.add_argument("--epochs", type=int, default=DEFAULT_EPOCHS, help="Max training epochs")
    parser.add_argument("--batch-size", type=int, default=DEFAULT_BATCH_SIZE, help="Mini-batch size")
    parser.add_argument("--lr", type=float, default=DEFAULT_LR, help="Adam learning rate")
    parser.add_argument("--l2", type=float, default=DEFAULT_L2, help="L2 weight decay")
    parser.add_argument("--patience", type=int, default=DEFAULT_PATIENCE, help="Early stopping patience")
    parser.add_argument("--max-seconds", type=float, default=DEFAULT_MAX_SECONDS, help="Max training wall-clock seconds")
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    artifact = train_surrogate(
        args.input,
        seed=args.seed,
        hidden_dims=args.hidden,
        epochs=args.epochs,
        batch_size=args.batch_size,
        lr=args.lr,
        l2=args.l2,
        patience=args.patience,
        max_seconds=args.max_seconds,
    )
    atomic_write_json(args.out, artifact)
    summary = {
        "out": str(args.out),
        "schema": artifact["schema"],
        "research_only": artifact["research_only"],
        "seed": artifact["seed"],
        "dataset": artifact["dataset"],
        "training": artifact["training"],
        "test_mlp": artifact["metrics"]["test"]["mlp"],
        "vs_baseline": artifact["metrics"]["vs_baseline"],
    }
    print(json.dumps(summary, indent=2, sort_keys=True, allow_nan=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
