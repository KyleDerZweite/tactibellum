#!/usr/bin/env python3
"""Offline single-round simultaneous self-play policy trainer and evaluator.

Consumes simultaneous payoff matrices exported as JSONL from ``eval_coach.rs``.
Each record represents a single-round restricted simultaneous game with:
  - ``matrix``: 2D list of floats (own/blue reactor damage margin)
  - ``split``: ``"train"`` or ``"test"``
  - ``battle``: anonymous battle identifier
  - ``round``: integer round number
  - ``own_actions``: list of legal action labels for blue
  - ``enemy_actions``: list of legal action labels for red

Scope limitation:
  This harness operates strictly on single-round simultaneous payoff matrices.
  It does NOT roll forward multi-round state, supply carry, or terminal match
  outcomes, and makes no multi-round or live win-rate claims.
"""

from __future__ import annotations

import argparse
import dataclasses
import gzip
import json
import math
import pathlib
import random
from typing import Any, Protocol


@dataclasses.dataclass(frozen=True)
class Observation:
    """Observable decision context for one seat.

    Contains only information visible to that seat at decision time: the round
    number and its own legal action labels. Never includes enemy actions,
    payoff matrices, battle IDs, or split labels.
    """

    round_number: int
    legal_actions: tuple[str, ...]


@dataclasses.dataclass(frozen=True)
class MatrixRecord:
    """Validated single-round simultaneous payoff matrix."""

    battle: str
    round_number: int
    split: str
    own_actions: tuple[str, ...]
    enemy_actions: tuple[str, ...]
    matrix: tuple[tuple[float, ...], ...]


class Policy(Protocol):
    """Interface for masked single-round policies."""

    name: str

    def action_probs(self, obs: Observation) -> list[float]:
        """Return a probability distribution over ``obs.legal_actions``."""
        ...


class UniformPolicy:
    """Frozen baseline that plays uniformly over legal actions."""

    def __init__(self, name: str = "uniform") -> None:
        self.name = name

    def action_probs(self, obs: Observation) -> list[float]:
        n = len(obs.legal_actions)
        if n == 0:
            raise ValueError("Observation has no legal actions")
        return [1.0 / n] * n


class SaveOnlyPolicy:
    """Frozen baseline that selects 'Save' when legal, else the first legal action."""

    def __init__(self, name: str = "save_only") -> None:
        self.name = name

    def action_probs(self, obs: Observation) -> list[float]:
        n = len(obs.legal_actions)
        if n == 0:
            raise ValueError("Observation has no legal actions")
        probs = [0.0] * n
        for idx, label in enumerate(obs.legal_actions):
            if label.strip().lower() == "save":
                probs[idx] = 1.0
                return probs
        probs[0] = 1.0
        return probs


def _round_bucket(round_number: int) -> str:
    if round_number <= 3:
        return "early"
    if round_number <= 6:
        return "mid"
    return "late"


def _action_features(round_number: int, action_label: str) -> tuple[str, ...]:
    norm = action_label.strip().lower()
    bucket = _round_bucket(round_number)
    is_save = "is_save" if norm == "save" else "is_spend"
    return (
        f"act:{norm}",
        f"bucket:{bucket}:act:{norm}",
        f"kind:{is_save}",
        f"bucket:{bucket}:kind:{is_save}",
    )


def _softmax(logits: list[float]) -> list[float]:
    if not logits:
        raise ValueError("Cannot compute softmax of empty logits")
    max_logit = max(logits)
    exps = [math.exp(x - max_logit) for x in logits]
    total = sum(exps)
    return [e / total for e in exps]


class MaskedLinearPolicy:
    """Linear-softmax policy masked to the legal actions in each Observation."""

    def __init__(
        self,
        name: str = "learned",
        weights: dict[str, float] | None = None,
    ) -> None:
        self.name = name
        self.weights: dict[str, float] = dict(weights) if weights is not None else {}

    def clone(self, name: str) -> MaskedLinearPolicy:
        return MaskedLinearPolicy(name=name, weights=dict(self.weights))

    def logits(self, obs: Observation) -> list[float]:
        if not obs.legal_actions:
            raise ValueError("Observation has no legal actions")
        out: list[float] = []
        for label in obs.legal_actions:
            score = 0.0
            for feat in _action_features(obs.round_number, label):
                score += self.weights.get(feat, 0.0)
            out.append(score)
        return out

    def action_probs(self, obs: Observation) -> list[float]:
        return _softmax(self.logits(obs))

    def sample_action(self, obs: Observation, rng: random.Random) -> tuple[int, list[float]]:
        probs = self.action_probs(obs)
        u = rng.random()
        acc = 0.0
        for idx, p in enumerate(probs):
            acc += p
            if u <= acc:
                return idx, probs
        return len(probs) - 1, probs

    def update_reinforce(
        self,
        obs: Observation,
        chosen_idx: int,
        probs: list[float],
        advantage: float,
        learning_rate: float,
        weight_decay: float = 1e-3,
        entropy_coef: float = 0.01,
    ) -> None:
        """Apply a masked policy-gradient update for one simultaneous decision."""
        n = len(obs.legal_actions)
        if not (0 <= chosen_idx < n):
            raise ValueError(f"Illegal action index {chosen_idx} for {n} legal actions")

        entropy = -sum(p * math.log(max(p, 1e-12)) for p in probs)
        for idx, label in enumerate(obs.legal_actions):
            indicator = 1.0 if idx == chosen_idx else 0.0
            p = probs[idx]
            # d/d(logit_idx) [ advantage * log(p_chosen) + entropy_coef * H(p) ]
            grad_pg = advantage * (indicator - p)
            grad_ent = entropy_coef * (-p * (math.log(max(p, 1e-12)) + entropy))
            grad = grad_pg + grad_ent
            for feat in _action_features(obs.round_number, label):
                old_w = self.weights.get(feat, 0.0)
                new_w = old_w * (1.0 - learning_rate * weight_decay) + learning_rate * grad
                self.weights[feat] = new_w


def _win_indicator(margin: float) -> float:
    if margin > 0.0:
        return 1.0
    if margin < 0.0:
        return 0.0
    return 0.5


def load_records(input_path: pathlib.Path | str) -> list[MatrixRecord]:
    """Load and validate JSONL payoff matrix records from disk."""
    path = pathlib.Path(input_path)
    opener = gzip.open if path.suffix == ".gz" else open
    records: list[MatrixRecord] = []
    splits_by_battle: dict[str, set[str]] = {}

    with opener(path, "rt", encoding="utf-8") as fh:
        for line_no, raw_line in enumerate(fh, start=1):
            line = raw_line.strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
            except json.JSONDecodeError as exc:
                raise ValueError(f"Invalid JSON on line {line_no}: {exc}") from exc
            if not isinstance(obj, dict):
                raise ValueError(f"Line {line_no}: expected JSON object")

            if obj.get("schema") != "payoff/v1" or obj.get("build") != "2386":
                raise ValueError(f"Line {line_no}: expected a build-2386 payoff/v1 record")
            required = ("matrix", "split", "battle", "round", "own_actions", "enemy_actions")
            for key in required:
                if key not in obj:
                    raise ValueError(f"Line {line_no}: missing required key {key!r}")

            split = str(obj["split"])
            if split not in ("train", "test"):
                raise ValueError(f"Line {line_no}: split must be 'train' or 'test', got {split!r}")

            battle = str(obj["battle"])
            round_num = int(obj["round"])
            if round_num < 1:
                raise ValueError(f"Line {line_no}: round must be >= 1, got {round_num}")

            own_actions = tuple(str(a) for a in obj["own_actions"])
            enemy_actions = tuple(str(a) for a in obj["enemy_actions"])
            raw_matrix = obj["matrix"]
            if not isinstance(raw_matrix, list) or len(raw_matrix) == 0:
                raise ValueError(f"Line {line_no}: matrix must be a non-empty list of lists")
            if len(raw_matrix) != len(own_actions):
                raise ValueError(
                    f"Line {line_no}: matrix rows ({len(raw_matrix)}) != own_actions ({len(own_actions)})"
                )
            if len(enemy_actions) == 0:
                raise ValueError(f"Line {line_no}: enemy_actions must be non-empty")

            matrix_rows: list[tuple[float, ...]] = []
            for r_idx, row in enumerate(raw_matrix):
                if not isinstance(row, list) or len(row) != len(enemy_actions):
                    raise ValueError(
                        f"Line {line_no}: matrix row {r_idx} length does not match enemy_actions ({len(enemy_actions)})"
                    )
                vals: list[float] = []
                for val in row:
                    fval = float(val)
                    if not math.isfinite(fval):
                        raise ValueError(f"Line {line_no}: non-finite matrix value {val!r}")
                    vals.append(fval)
                matrix_rows.append(tuple(vals))

            splits_by_battle.setdefault(battle, set()).add(split)
            records.append(
                MatrixRecord(
                    battle=battle,
                    round_number=round_num,
                    split=split,
                    own_actions=own_actions,
                    enemy_actions=enemy_actions,
                    matrix=tuple(matrix_rows),
                )
            )

    leaked = sorted(b for b, s in splits_by_battle.items() if len(s) > 1)
    if leaked:
        raise ValueError(f"Battle split leakage detected across train/test: {leaked[:5]}")
    if not records:
        raise ValueError("Input JSONL contains no records")
    return records


def _validate_probs(probs: list[float], expected_len: int) -> int:
    """Return 0 if distribution is valid and legal, else 1."""
    if len(probs) != expected_len:
        return 1
    total = 0.0
    for p in probs:
        if not math.isfinite(p) or p < -1e-9:
            return 1
        total += p
    if abs(total - 1.0) > 1e-6:
        return 1
    return 0


def _expected_payoff(
    p_blue: list[float],
    p_red: list[float],
    matrix: tuple[tuple[float, ...], ...],
) -> tuple[float, float]:
    """Return (expected_blue_margin, expected_blue_win_rate)."""
    exp_margin = 0.0
    exp_win = 0.0
    for i, pb in enumerate(p_blue):
        if pb == 0.0:
            continue
        row = matrix[i]
        for j, pr in enumerate(p_red):
            if pr == 0.0:
                continue
            w = pb * pr
            m = row[j]
            exp_margin += w * m
            exp_win += w * _win_indicator(m)
    return exp_margin, exp_win


def _bootstrap_ci(
    values: list[float],
    rng: random.Random,
    n_resamples: int = 1000,
    alpha: float = 0.05,
) -> dict[str, float]:
    """Compute mean and deterministic percentile bootstrap confidence interval."""
    n = len(values)
    if n == 0:
        raise ValueError("Cannot compute confidence interval on empty values")
    mean_val = sum(values) / n
    if n == 1:
        return {"mean": mean_val, "ci_low": mean_val, "ci_high": mean_val}

    means: list[float] = []
    for _ in range(n_resamples):
        sample_sum = 0.0
        for _ in range(n):
            sample_sum += values[rng.randrange(n)]
        means.append(sample_sum / n)
    means.sort()
    low_idx = max(0, min(n_resamples - 1, int(math.floor((alpha / 2.0) * n_resamples))))
    high_idx = max(0, min(n_resamples - 1, int(math.ceil((1.0 - alpha / 2.0) * n_resamples)) - 1))
    return {
        "mean": mean_val,
        "ci_low": means[low_idx],
        "ci_high": means[high_idx],
    }


def evaluate_paired_seat_swapped(
    candidate: Policy,
    opponent: Policy,
    records: list[MatrixRecord],
    seed: int = 42,
    n_bootstrap: int = 1000,
) -> dict[str, Any]:
    """Evaluate candidate vs frozen opponent with paired seat swapping on held-out battles."""
    if not records:
        raise ValueError("Evaluation requires at least one held-out record")

    illegal_actions = 0
    by_battle: dict[str, list[tuple[float, float, float, float]]] = {}

    for rec in records:
        obs_blue = Observation(round_number=rec.round_number, legal_actions=rec.own_actions)
        obs_red = Observation(round_number=rec.round_number, legal_actions=rec.enemy_actions)

        # Seat 1: candidate plays blue, opponent plays red.
        cand_blue_p = candidate.action_probs(obs_blue)
        opp_red_p = opponent.action_probs(obs_red)
        illegal_actions += _validate_probs(cand_blue_p, len(rec.own_actions))
        illegal_actions += _validate_probs(opp_red_p, len(rec.enemy_actions))
        blue_margin, blue_win = _expected_payoff(cand_blue_p, opp_red_p, rec.matrix)

        # Seat 2 (swapped): candidate plays red, opponent plays blue.
        opp_blue_p = opponent.action_probs(obs_blue)
        cand_red_p = candidate.action_probs(obs_red)
        illegal_actions += _validate_probs(opp_blue_p, len(rec.own_actions))
        illegal_actions += _validate_probs(cand_red_p, len(rec.enemy_actions))
        opp_as_blue_margin, opp_as_blue_win = _expected_payoff(opp_blue_p, cand_red_p, rec.matrix)
        red_margin = -opp_as_blue_margin
        red_win = 1.0 - opp_as_blue_win

        paired_margin = 0.5 * (blue_margin + red_margin)
        paired_win = 0.5 * (blue_win + red_win)
        by_battle.setdefault(rec.battle, []).append((paired_margin, paired_win, blue_win, red_win))

    battle_ids = sorted(by_battle.keys())
    battle_margins: list[float] = []
    battle_win_rates: list[float] = []
    battle_win_rate_diffs: list[float] = []
    battle_blue_wins: list[float] = []
    battle_red_wins: list[float] = []

    for bid in battle_ids:
        rows = by_battle[bid]
        k = len(rows)
        m_avg = sum(r[0] for r in rows) / k
        w_avg = sum(r[1] for r in rows) / k
        b_avg = sum(r[2] for r in rows) / k
        r_avg = sum(r[3] for r in rows) / k
        battle_margins.append(m_avg)
        battle_win_rates.append(w_avg)
        battle_win_rate_diffs.append(2.0 * w_avg - 1.0)
        battle_blue_wins.append(b_avg)
        battle_red_wins.append(r_avg)

    rng = random.Random(seed)
    margin_ci = _bootstrap_ci(battle_margins, rng, n_resamples=n_bootstrap)
    win_rate_ci = _bootstrap_ci(battle_win_rates, rng, n_resamples=n_bootstrap)
    win_rate_diff_ci = _bootstrap_ci(battle_win_rate_diffs, rng, n_resamples=n_bootstrap)

    return {
        "candidate": candidate.name,
        "opponent": opponent.name,
        "battles": len(battle_ids),
        "rounds": len(records),
        "illegal_actions": illegal_actions,
        "paired_margin": margin_ci,
        "paired_win_rate": win_rate_ci,
        "paired_win_rate_diff": win_rate_diff_ci,
        "blue_seat_win_rate": sum(battle_blue_wins) / len(battle_blue_wins),
        "red_seat_win_rate": sum(battle_red_wins) / len(battle_red_wins),
        "ci_level": 0.95,
        "bootstrap_resamples": n_bootstrap,
    }


def train_selfplay(
    train_records: list[MatrixRecord],
    seed: int = 42,
    generations: int = 4,
    steps_per_generation: int = 200,
    learning_rate: float = 0.08,
) -> tuple[MaskedLinearPolicy, list[Policy], list[dict[str, Any]], int]:
    """Train a masked policy via seeded simultaneous updates against frozen opponents."""
    if not train_records:
        raise ValueError("Training requires at least one train record")

    rng = random.Random(seed)
    learner = MaskedLinearPolicy(name="learned")
    frozen_pool: list[Policy] = [
        UniformPolicy(name="uniform"),
        SaveOnlyPolicy(name="save_only"),
        learner.clone(name="frozen_v0"),
    ]
    history: list[dict[str, Any]] = []
    illegal_actions = 0
    running_baseline = 0.0
    baseline_alpha = 0.05

    for gen in range(1, generations + 1):
        gen_margin_sum = 0.0
        gen_win_sum = 0.0
        gen_decisions = 0

        for _ in range(steps_per_generation):
            rec = train_records[rng.randrange(len(train_records))]
            opp = frozen_pool[rng.randrange(len(frozen_pool))]

            obs_blue = Observation(round_number=rec.round_number, legal_actions=rec.own_actions)
            obs_red = Observation(round_number=rec.round_number, legal_actions=rec.enemy_actions)

            # Seat 1: learner as blue, frozen opponent as red.
            i_blue, p_blue = learner.sample_action(obs_blue, rng)
            illegal_actions += _validate_probs(p_blue, len(rec.own_actions))
            opp_red_probs = opp.action_probs(obs_red)
            illegal_actions += _validate_probs(opp_red_probs, len(rec.enemy_actions))
            j_red = _sample_from_probs(opp_red_probs, rng)

            margin_blue = rec.matrix[i_blue][j_red]
            reward_blue = _win_indicator(margin_blue) + 0.05 * math.tanh(margin_blue / 400.0)
            adv_blue = reward_blue - running_baseline
            running_baseline += baseline_alpha * adv_blue
            learner.update_reinforce(
                obs=obs_blue,
                chosen_idx=i_blue,
                probs=p_blue,
                advantage=adv_blue,
                learning_rate=learning_rate,
            )
            gen_margin_sum += margin_blue
            gen_win_sum += _win_indicator(margin_blue)
            gen_decisions += 1

            # Seat 2 (swapped): learner as red, frozen opponent as blue.
            opp_blue_probs = opp.action_probs(obs_blue)
            illegal_actions += _validate_probs(opp_blue_probs, len(rec.own_actions))
            i_opp = _sample_from_probs(opp_blue_probs, rng)
            j_learner, p_red = learner.sample_action(obs_red, rng)
            illegal_actions += _validate_probs(p_red, len(rec.enemy_actions))

            margin_red = -rec.matrix[i_opp][j_learner]
            reward_red = _win_indicator(margin_red) + 0.05 * math.tanh(margin_red / 400.0)
            adv_red = reward_red - running_baseline
            running_baseline += baseline_alpha * adv_red
            learner.update_reinforce(
                obs=obs_red,
                chosen_idx=j_learner,
                probs=p_red,
                advantage=adv_red,
                learning_rate=learning_rate,
            )
            gen_margin_sum += margin_red
            gen_win_sum += _win_indicator(margin_red)
            gen_decisions += 1

        snapshot = learner.clone(name=f"frozen_v{gen}")
        frozen_pool.append(snapshot)
        history.append(
            {
                "generation": gen,
                "steps": steps_per_generation,
                "decisions": gen_decisions,
                "frozen_pool_size": len(frozen_pool),
                "mean_train_margin": gen_margin_sum / gen_decisions,
                "mean_train_win_rate": gen_win_sum / gen_decisions,
            }
        )

    return learner, frozen_pool, history, illegal_actions


def _sample_from_probs(probs: list[float], rng: random.Random) -> int:
    u = rng.random()
    acc = 0.0
    for idx, p in enumerate(probs):
        acc += p
        if u <= acc:
            return idx
    return len(probs) - 1


def run(input_path: pathlib.Path, seed: int = 42) -> dict[str, Any]:
    """Run offline masked self-play training and paired seat-swapped held-out evaluation.

    Returns a strictly JSON-serializable dictionary.
    """
    records = load_records(input_path)
    train_records = [r for r in records if r.split == "train"]
    test_records = [r for r in records if r.split == "test"]
    if not train_records:
        raise ValueError("Input JSONL has no 'train' split records")
    if not test_records:
        raise ValueError("Input JSONL has no 'test' split records")

    train_battles = sorted({r.battle for r in train_records})
    test_battles = sorted({r.battle for r in test_records})

    learner, frozen_pool, history, train_illegal = train_selfplay(
        train_records=train_records,
        seed=seed,
    )

    # Evaluate final learned policy against key frozen opponents on held-out battles.
    eval_opponents: list[Policy] = [
        frozen_pool[0],  # uniform
        frozen_pool[1],  # save_only
        frozen_pool[2],  # frozen_v0 (initial)
    ]
    if len(frozen_pool) > 4:
        eval_opponents.append(frozen_pool[-2])  # previous frozen generation

    evaluations: dict[str, Any] = {}
    eval_illegal = 0
    for idx, opp in enumerate(eval_opponents):
        res = evaluate_paired_seat_swapped(
            candidate=learner,
            opponent=opp,
            records=test_records,
            seed=seed + 1000 + idx,
        )
        eval_illegal += int(res["illegal_actions"])
        evaluations[opp.name] = res

    return {
        "seed": seed,
        "scope": {
            "single_round_simultaneous_matrix_only": True,
            "multi_round_rollout": False,
            "note": (
                "Offline single-round simultaneous payoff matrix harness only. "
                "Does not model multi-round economy carry, HP persistence, or "
                "terminal match win rates."
            ),
        },
        "dataset": {
            "train_rounds": len(train_records),
            "train_battles": len(train_battles),
            "test_rounds": len(test_records),
            "test_battles": len(test_battles),
        },
        "training": {
            "generations": len(history),
            "illegal_actions": train_illegal,
            "history": history,
            "num_weights": len(learner.weights),
            "weights": dict(sorted(learner.weights.items())),
        },
        "evaluation": {
            "illegal_actions": eval_illegal,
            "matchups": evaluations,
        },
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Offline single-round simultaneous self-play harness."
    )
    parser.add_argument("input", type=pathlib.Path, help="Path to payoff matrix JSONL(.gz)")
    parser.add_argument("--seed", type=int, default=42, help="Deterministic RNG seed")
    args = parser.parse_args(argv)
    result = run(args.input, seed=args.seed)
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
