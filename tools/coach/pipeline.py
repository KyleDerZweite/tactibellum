#!/usr/bin/env python3
"""Offline ML pipeline for Tactibellum coaching (build 2386, Python stdlib only).

Trains and evaluates three small models on round-to-round transitions from
data/corpus/local.jsonl.gz (build 2386 only), split strictly by battle with
no future leakage:
  1. opponent: Opponent next-buy predictor (global prior + contextual OVR logistic)
  2. policy:   Policy shortlist ranker (global prior + contextual OVR logistic)
  3. value:    Long-term match-win value estimator (L2 logistic regression)

Exports a compact JSON artifact (tools/coach/model.json) that satisfies the
shared Rust contract: top-level `policy` and `opponent` objects mapping numeric
unit ID strings to nonnegative global frequency prior f64 values, plus
documented `value` parameters and contextual weights.
"""

from __future__ import annotations

import argparse
import collections
import gzip
import hashlib
import json
import math
import pathlib
import random
from typing import Any

DEFAULT_CORPUS = pathlib.Path("data/corpus/local.jsonl.gz")
DEFAULT_OUTPUT = pathlib.Path("tools/coach/model.json")
TARGET_BUILD = "2386"
DEFAULT_SEED = 2386

VALUE_FEATURES = [
    "round_norm",
    "hp_diff_norm",
    "hp_ratio",
    "army_val_diff_norm",
    "unit_count_diff_norm",
    "avg_level_diff",
    "tech_count_diff_norm",
    "won_prev_round",
]


def sigmoid(z: float) -> float:
    if z >= 0.0:
        ez = math.exp(-min(z, 60.0))
        return 1.0 / (1.0 + ez)
    ez = math.exp(max(z, -60.0))
    return ez / (1.0 + ez)


def load_2386_battles(corpus_path: pathlib.Path) -> tuple[list[list[dict[str, Any]]], dict[str, int]]:
    """Load build-2386 1v1 rows grouped by battle and sorted by round.

    Battle keys are used only in-memory for grouping and deterministic splitting;
    they are discarded before any output is emitted.
    """
    by_battle: dict[str, list[dict[str, Any]]] = collections.defaultdict(list)
    stats = {
        "total_rows_read": 0,
        "rows_2386": 0,
        "rows_other_build": 0,
        "battles_2386": 0,
    }
    with gzip.open(corpus_path, "rt", encoding="utf-8") as fh:
        for line in fh:
            stats["total_rows_read"] += 1
            row = json.loads(line)
            if str(row.get("build")) != TARGET_BUILD or row.get("mode") != "1v1":
                stats["rows_other_build"] += 1
                continue
            stats["rows_2386"] += 1
            by_battle[str(row["battle"])].append(row)

    # Sort battles deterministically by a salted hash of the battle key so
    # ordering is reproducible and never leaks raw battle identifiers.
    ordered_keys = sorted(
        by_battle.keys(),
        key=lambda k: hashlib.sha256(f"tb-coach-2386:{k}".encode("utf-8")).hexdigest(),
    )
    battles: list[list[dict[str, Any]]] = []
    for key in ordered_keys:
        rounds = sorted(by_battle[key], key=lambda r: int(r["round"]))
        battles.append(rounds)
    stats["battles_2386"] = len(battles)
    return battles, stats


def infer_match_winner(battle_rounds: list[dict[str, Any]]) -> str | None:
    """Infer match winner seat ('0' or '1') from the final round outcome."""
    # Missing terminal observations cannot be replaced by an earlier win.
    if not battle_rounds:
        return None
    outcome = _player_outcome_map(battle_rounds[-1])
    if set(outcome) == {"0", "1"}:
        for seat, other in (("0", "1"), ("1", "0")):
            if outcome[seat].get("result") in ("win", "draw") and outcome[other].get("result") == "lose":
                return seat
    return None


def _player_outcome_map(row: dict[str, Any]) -> dict[str, dict[str, Any]]:
    out = (row.get("snapshot") or {}).get("outcome") or {}
    return {str(p["player_id"]): p for p in out.get("players", [])}


def _summarize_player(player: dict[str, Any]) -> dict[str, Any]:
    units = player.get("units") or []
    unit_counts: dict[str, int] = collections.Counter()
    total_level = 0
    total_techs = 0
    for u in units:
        uid = str(u["unit_id"])
        unit_counts[uid] += 1
        total_level += int(u.get("level", 1))
        total_techs += len(u.get("tech_ids") or [])
    n_units = len(units)
    return {
        "unit_counts": dict(unit_counts),
        "n_units": n_units,
        "avg_level": (total_level / n_units) if n_units > 0 else 1.0,
        "total_techs": total_techs,
        "army_value": float(player.get("estimated_army_value", 0.0)),
        "unlocked": {str(x) for x in (player.get("unlocked_units") or [])},
    }


def _new_unit_buys(player: dict[str, Any]) -> list[str]:
    """Return numeric unit ID strings newly deployed in this round."""
    buys: list[str] = []
    for u in player.get("units") or []:
        if u.get("status") == "new":
            uid = str(u["unit_id"])
            if uid.isdigit():
                buys.append(uid)
    return buys


def build_transitions(battles: list[list[dict[str, Any]]]) -> list[dict[str, Any]]:
    """Extract (round r -> round r+1) transitions for both seats per battle.

    Strict no-future-leakage contract:
      - Input features come ONLY from round r's post-fight state (boards,
        unlocked units, army value, reactor_hp_after round r, round r result).
      - Targets for policy/opponent are newly deployed unit IDs in round r+1.
      - Target for value is whether the perspective seat wins the match.
    """
    transitions: list[dict[str, Any]] = []
    for battle_idx, rounds in enumerate(battles):
        winner_seat = infer_match_winner(rounds)
        for i in range(len(rounds) - 1):
            cur = rounds[i]
            nxt = rounds[i + 1]
            if int(nxt["round"]) != int(cur["round"]) + 1:
                continue
            cur_players = (cur.get("snapshot") or {}).get("players") or {}
            nxt_players = (nxt.get("snapshot") or {}).get("players") or {}
            if "0" not in cur_players or "1" not in cur_players:
                continue
            if "0" not in nxt_players or "1" not in nxt_players:
                continue
            cur_out = _player_outcome_map(cur)
            if "0" not in cur_out or "1" not in cur_out:
                continue

            s0 = _summarize_player(cur_players["0"])
            s1 = _summarize_player(cur_players["1"])
            buys_0 = _new_unit_buys(nxt_players["0"])
            buys_1 = _new_unit_buys(nxt_players["1"])

            for self_seat, opp_seat, self_s, opp_s, self_buys, opp_buys in (
                ("0", "1", s0, s1, buys_0, buys_1),
                ("1", "0", s1, s0, buys_1, buys_0),
            ):
                self_hp = float(cur_out[self_seat].get("reactor_hp_after", 0.0))
                opp_hp = float(cur_out[opp_seat].get("reactor_hp_after", 0.0))
                hp_sum = max(self_hp + opp_hp, 1.0)
                won_prev = 1.0 if cur_out[self_seat].get("result") == "win" else 0.0
                next_round = int(nxt["round"])
                value_feats = [
                    min(next_round / 10.0, 1.5),
                    (self_hp - opp_hp) / 2000.0,
                    (self_hp / hp_sum) - 0.5,
                    (self_s["army_value"] - opp_s["army_value"]) / 2000.0,
                    (self_s["n_units"] - opp_s["n_units"]) / 10.0,
                    self_s["avg_level"] - opp_s["avg_level"],
                    (self_s["total_techs"] - opp_s["total_techs"]) / 5.0,
                    won_prev,
                ]
                transitions.append(
                    {
                        "battle_idx": battle_idx,
                        "round": int(cur["round"]),
                        "next_round": next_round,
                        "self_units": self_s["unit_counts"],
                        "opp_units": opp_s["unit_counts"],
                        "self_unlocked": sorted(self_s["unlocked"]),
                        "opp_unlocked": sorted(opp_s["unlocked"]),
                        "value_features": value_feats,
                        "policy_buys": self_buys,
                        "opponent_buys": opp_buys,
                        "match_win": None if winner_seat is None else (1 if winner_seat == self_seat else 0),
                    }
                )
    return transitions


def split_by_battle(
    num_battles: int,
    train_frac: float = 0.70,
    val_frac: float = 0.15,
    seed: int = DEFAULT_SEED,
) -> dict[str, set[int]]:
    """Deterministically partition battle indices into disjoint train/val/test sets."""
    indices = list(range(num_battles))
    rng = random.Random(seed)
    rng.shuffle(indices)
    n_train = max(1, int(round(num_battles * train_frac)))
    n_val = max(1, int(round(num_battles * val_frac)))
    if n_train + n_val >= num_battles:
        n_val = max(1, num_battles - n_train - 1)
    train_set = set(indices[:n_train])
    val_set = set(indices[n_train : n_train + n_val])
    test_set = set(indices[n_train + n_val :])
    return {"train": train_set, "val": val_set, "test": test_set}


def collect_unit_vocab(transitions: list[dict[str, Any]]) -> list[str]:
    """Collect sorted numeric unit ID strings seen across the corpus."""
    vocab: set[str] = set()
    for t in transitions:
        for uid in t["self_units"]:
            if uid.isdigit():
                vocab.add(uid)
        for uid in t["opp_units"]:
            if uid.isdigit():
                vocab.add(uid)
        for uid in t["policy_buys"]:
            vocab.add(uid)
        for uid in t["opponent_buys"]:
            vocab.add(uid)
    return sorted(vocab, key=lambda x: int(x))


def fit_global_prior(
    transitions: list[dict[str, Any]],
    target_key: str,
    vocab: list[str],
    alpha: float = 0.5,
) -> dict[str, float]:
    """Laplace-smoothed empirical frequency prior over numeric unit ID strings."""
    counts: dict[str, int] = collections.Counter()
    total = 0
    for t in transitions:
        for uid in t[target_key]:
            if uid in vocab:
                counts[uid] += 1
                total += 1
    denom = float(total) + alpha * len(vocab)
    prior = {uid: round((counts.get(uid, 0) + alpha) / denom, 8) for uid in vocab}
    return prior


def _standardize_fit(xs: list[list[float]]) -> tuple[list[float], list[float]]:
    n = len(xs)
    d = len(xs[0])
    means = [sum(row[j] for row in xs) / n for j in range(d)]
    stds = []
    for j in range(d):
        var = sum((row[j] - means[j]) ** 2 for row in xs) / max(n, 1)
        s = math.sqrt(var)
        stds.append(s if s > 1e-8 else 1.0)
    return means, stds


def _standardize_apply(xs: list[list[float]], means: list[float], stds: list[float]) -> list[list[float]]:
    return [[(row[j] - means[j]) / stds[j] for j in range(len(means))] for row in xs]


def fit_l2_logistic(
    xs: list[list[float]],
    ys: list[int],
    l2: float = 1.0,
    lr: float = 0.15,
    epochs: int = 250,
) -> tuple[list[float], float]:
    """Batch gradient descent for L2-regularized binary logistic regression."""
    n = len(xs)
    d = len(xs[0])
    w = [0.0] * d
    b = 0.0
    if n == 0:
        return w, b
    pos_rate = sum(ys) / n
    pos_rate = min(max(pos_rate, 1e-4), 1.0 - 1e-4)
    b = math.log(pos_rate / (1.0 - pos_rate))
    for _ in range(epochs):
        grad_w = [0.0] * d
        grad_b = 0.0
        for row, y in zip(xs, ys):
            z = b + sum(wj * xj for wj, xj in zip(w, row))
            err = sigmoid(z) - y
            grad_b += err
            for j in range(d):
                grad_w[j] += err * row[j]
        inv_n = 1.0 / n
        b -= lr * grad_b * inv_n
        for j in range(d):
            w[j] -= lr * (grad_w[j] * inv_n + l2 * w[j] * inv_n)
    return w, b


def predict_logistic_probs(xs: list[list[float]], w: list[float], b: float) -> list[float]:
    return [sigmoid(b + sum(wj * xj for wj, xj in zip(w, row))) for row in xs]


def binary_metrics(probs: list[float], ys: list[int]) -> dict[str, float]:
    n = len(ys)
    if n == 0:
        return {"n": 0, "accuracy": 0.0, "brier": 0.0, "log_loss": 0.0, "roc_auc": 0.5, "ece": 0.0}
    correct = sum(1 for p, y in zip(probs, ys) if (p >= 0.5) == (y == 1))
    brier = sum((p - y) ** 2 for p, y in zip(probs, ys)) / n
    eps = 1e-7
    ll = -sum(
        y * math.log(min(max(p, eps), 1.0 - eps)) + (1 - y) * math.log(min(max(1.0 - p, eps), 1.0 - eps))
        for p, y in zip(probs, ys)
    ) / n
    # ROC-AUC via pairwise concordance.
    pos = [p for p, y in zip(probs, ys) if y == 1]
    neg = [p for p, y in zip(probs, ys) if y == 0]
    if pos and neg:
        wins = 0.0
        for pp in pos:
            for np_ in neg:
                if pp > np_:
                    wins += 1.0
                elif pp == np_:
                    wins += 0.5
        auc = wins / (len(pos) * len(neg))
    else:
        auc = 0.5
    # 5-bin ECE.
    ece = 0.0
    for k in range(5):
        lo, hi = k * 0.2, (k + 1) * 0.2
        bucket = [(p, y) for p, y in zip(probs, ys) if (lo <= p < hi) or (k == 4 and p == 1.0)]
        if bucket:
            avg_p = sum(p for p, _ in bucket) / len(bucket)
            avg_y = sum(y for _, y in bucket) / len(bucket)
            ece += (len(bucket) / n) * abs(avg_p - avg_y)
    return {
        "n": n,
        "accuracy": round(correct / n, 4),
        "brier": round(brier, 4),
        "log_loss": round(ll, 4),
        "roc_auc": round(auc, 4),
        "ece": round(ece, 4),
    }


def _context_features_for_unit(t: dict[str, Any], uid: str, role: str) -> list[float]:
    """Compact per-unit contextual features using ONLY round-r observable state.

    role='policy': predicting self's next buy.
    role='opponent': predicting opponent's next buy.
    """
    if role == "policy":
        actor_units = t["self_units"]
        other_units = t["opp_units"]
        actor_unlocked = t["self_unlocked"]
        hp_diff = t["value_features"][1]
    else:
        actor_units = t["opp_units"]
        other_units = t["self_units"]
        actor_unlocked = t["opp_unlocked"]
        hp_diff = -t["value_features"][1]

    r = t["next_round"]
    early = 1.0 if r <= 3 else 0.0
    mid = 1.0 if 4 <= r <= 6 else 0.0
    late = 1.0 if r >= 7 else 0.0
    actor_has = min(actor_units.get(uid, 0), 4) / 4.0
    other_has = min(other_units.get(uid, 0), 4) / 4.0
    is_unlocked = 1.0 if uid in actor_unlocked else 0.0
    return [early, mid, late, actor_has, other_has, is_unlocked, hp_diff]


CONTEXT_FEATURE_NAMES = [
    "round_early",
    "round_mid",
    "round_late",
    "actor_has_unit",
    "other_has_unit",
    "is_unlocked",
    "hp_diff_norm",
]


def fit_contextual_ranker(
    train_t: list[dict[str, Any]],
    val_t: list[dict[str, Any]],
    target_key: str,
    role: str,
    vocab: list[str],
) -> tuple[dict[str, dict[str, Any]], float]:
    """Fit compact per-unit L2 logistic models with L2 selected on val split."""
    best_l2 = 4.0
    best_val_mrr = -1.0
    best_models: dict[str, dict[str, Any]] = {}

    for l2 in (1.0, 4.0, 12.0):
        models: dict[str, dict[str, Any]] = {}
        for uid in vocab:
            xs = [_context_features_for_unit(t, uid, role) for t in train_t]
            ys = [1 if uid in t[target_key] else 0 for t in train_t]
            w, b = fit_l2_logistic(xs, ys, l2=l2, lr=0.2, epochs=120)
            models[uid] = {
                "weights": [round(x, 6) for x in w],
                "bias": round(b, 6),
            }
        val_m = evaluate_ranker(val_t, target_key, role, vocab, score_fn=lambda t, u, m=models: _score_contextual(t, u, role, m))
        if val_m["mrr"] > best_val_mrr:
            best_val_mrr = val_m["mrr"]
            best_l2 = l2
            best_models = models
    return best_models, best_l2


def _score_contextual(t: dict[str, Any], uid: str, role: str, models: dict[str, dict[str, Any]]) -> float:
    m = models[uid]
    feats = _context_features_for_unit(t, uid, role)
    z = m["bias"] + sum(w * x for w, x in zip(m["weights"], feats))
    return sigmoid(z)


def evaluate_ranker(
    transitions: list[dict[str, Any]],
    target_key: str,
    role: str,
    vocab: list[str],
    score_fn: Any,
) -> dict[str, float]:
    """Evaluate multi-label next-buy ranking on transitions with >=1 buy."""
    n_eval = 0
    hit1 = 0.0
    rec3 = 0.0
    rec5 = 0.0
    rec8 = 0.0
    mrr_sum = 0.0
    brier_sum = 0.0
    brier_cnt = 0

    for t in transitions:
        targets = set(t[target_key])
        if not targets:
            continue
        n_eval += 1
        scored = [(score_fn(t, uid), uid) for uid in vocab]
        scored.sort(key=lambda pair: (-pair[0], int(pair[1])))
        ranked = [uid for _, uid in scored]
        if ranked[0] in targets:
            hit1 += 1.0
        rec3 += len(targets.intersection(ranked[:3])) / len(targets)
        rec5 += len(targets.intersection(ranked[:5])) / len(targets)
        rec8 += len(targets.intersection(ranked[:8])) / len(targets)
        for rank_idx, uid in enumerate(ranked, start=1):
            if uid in targets:
                mrr_sum += 1.0 / rank_idx
                break
        for prob, uid in scored:
            y = 1.0 if uid in targets else 0.0
            brier_sum += (prob - y) ** 2
            brier_cnt += 1

    if n_eval == 0:
        return {"n": 0, "top1_hit": 0.0, "recall_at_3": 0.0, "recall_at_5": 0.0, "recall_at_8": 0.0, "mrr": 0.0, "brier": 0.0}
    return {
        "n": n_eval,
        "top1_hit": round(hit1 / n_eval, 4),
        "recall_at_3": round(rec3 / n_eval, 4),
        "recall_at_5": round(rec5 / n_eval, 4),
        "recall_at_8": round(rec8 / n_eval, 4),
        "mrr": round(mrr_sum / n_eval, 4),
        "brier": round(brier_sum / max(brier_cnt, 1), 5),
    }


def compute_rl_suitability(
    battles: list[list[dict[str, Any]]],
    transitions: list[dict[str, Any]],
    vocab: list[str],
    split: dict[str, set[int]],
) -> dict[str, Any]:
    """Concrete, data-grounded assessment of self-play / RL suitability."""
    buys_per_side_round = [len(t["policy_buys"]) for t in transitions]
    nonzero_buys = [b for b in buys_per_side_round if b > 0]
    avg_buys = sum(buys_per_side_round) / max(len(buys_per_side_round), 1)
    distinct_actions_per_round: list[int] = []
    for rounds in battles:
        for row in rounds:
            for p in ((row.get("snapshot") or {}).get("players") or {}).values():
                distinct_actions_per_round.append(len(p.get("actions") or []))
    avg_actions = sum(distinct_actions_per_round) / max(len(distinct_actions_per_round), 1)

    return {
        "verdict": "not_ready_for_tabula_rasa_self_play",
        "recommended_near_term": "offline_supervised_priors_and_value_for_search",
        "evidence": {
            "battles_2386": len(battles),
            "test_battles_2386": len(split["test"]),
            "transitions_2386": len(transitions),
            "distinct_unit_ids": len(vocab),
            "avg_new_unit_buys_per_side_round": round(avg_buys, 3),
            "rounds_with_new_buy_frac": round(len(nonzero_buys) / max(len(buys_per_side_round), 1), 4),
            "avg_raw_actions_per_side_round": round(avg_actions, 2),
            "unit_choice_unconstrained_two_unit_pairs": len(vocab) * (len(vocab) + 1) // 2,
        },
    }


def run_pipeline(
    corpus_path: pathlib.Path = DEFAULT_CORPUS,
    output_path: pathlib.Path | None = DEFAULT_OUTPUT,
    seed: int = DEFAULT_SEED,
) -> dict[str, Any]:
    battles, load_stats = load_2386_battles(corpus_path)
    transitions = build_transitions(battles)
    split = split_by_battle(len(battles), seed=seed)

    train_t = [t for t in transitions if t["battle_idx"] in split["train"]]
    vocab = collect_unit_vocab(train_t)
    val_t = [t for t in transitions if t["battle_idx"] in split["val"]]
    test_t = [t for t in transitions if t["battle_idx"] in split["test"]]

    # 1. Global frequency priors (shared Rust contract: numeric unit ID -> nonnegative f64).
    policy_prior = fit_global_prior(train_t, "policy_buys", vocab)
    opponent_prior = fit_global_prior(train_t, "opponent_buys", vocab)

    # 2. Contextual models for policy shortlist and opponent next-buy.
    policy_ctx, policy_l2 = fit_contextual_ranker(train_t, val_t, "policy_buys", "policy", vocab)
    opponent_ctx, opponent_l2 = fit_contextual_ranker(train_t, val_t, "opponent_buys", "opponent", vocab)

    uniform_score = 1.0 / max(len(vocab), 1)
    policy_metrics = {
        "baseline_uniform": evaluate_ranker(test_t, "policy_buys", "policy", vocab, lambda _t, _u: uniform_score),
        "baseline_global_prior": evaluate_ranker(test_t, "policy_buys", "policy", vocab, lambda _t, u: policy_prior[u]),
        "contextual_logistic": evaluate_ranker(
            test_t, "policy_buys", "policy", vocab, lambda t, u: _score_contextual(t, u, "policy", policy_ctx)
        ),
    }
    opponent_metrics = {
        "baseline_uniform": evaluate_ranker(test_t, "opponent_buys", "opponent", vocab, lambda _t, _u: uniform_score),
        "baseline_global_prior": evaluate_ranker(test_t, "opponent_buys", "opponent", vocab, lambda _t, u: opponent_prior[u]),
        "contextual_logistic": evaluate_ranker(
            test_t, "opponent_buys", "opponent", vocab, lambda t, u: _score_contextual(t, u, "opponent", opponent_ctx)
        ),
    }

    # 3. Long-term match-win value model.
    val_train = [t for t in train_t if t["match_win"] is not None]
    val_val = [t for t in val_t if t["match_win"] is not None]
    val_test = [t for t in test_t if t["match_win"] is not None]

    x_train_raw = [t["value_features"] for t in val_train]
    y_train = [int(t["match_win"]) for t in val_train]
    x_val_raw = [t["value_features"] for t in val_val]
    y_val = [int(t["match_win"]) for t in val_val]
    x_test_raw = [t["value_features"] for t in val_test]
    y_test = [int(t["match_win"]) for t in val_test]

    means, stds = _standardize_fit(x_train_raw)
    x_train = _standardize_apply(x_train_raw, means, stds)
    x_val = _standardize_apply(x_val_raw, means, stds)
    x_test = _standardize_apply(x_test_raw, means, stds)

    best_val_l2 = 1.0
    best_val_ll = float("inf")
    best_w, best_b = [0.0] * len(VALUE_FEATURES), 0.0
    for l2 in (0.1, 1.0, 5.0, 15.0):
        w, b = fit_l2_logistic(x_train, y_train, l2=l2, lr=0.15, epochs=300)
        m = binary_metrics(predict_logistic_probs(x_val, w, b), y_val)
        if m["log_loss"] < best_val_ll:
            best_val_ll = m["log_loss"]
            best_val_l2 = l2
            best_w, best_b = w, b

    value_probs_test = predict_logistic_probs(x_test, best_w, best_b)
    hp_heuristic_probs = [sigmoid(3.0 * t["value_features"][1]) for t in val_test]
    const_probs = [0.5] * len(y_test)

    value_metrics = {
        "baseline_constant_0.5": binary_metrics(const_probs, y_test),
        "baseline_hp_lead": binary_metrics(hp_heuristic_probs, y_test),
        "l2_logistic": binary_metrics(value_probs_test, y_test),
    }

    rl_suitability = compute_rl_suitability(battles, transitions, vocab, split)

    artifact = {
        "schema_version": 1,
        "build": TARGET_BUILD,
        "seed": seed,
        # Shared Rust contract: numeric unit ID strings -> nonnegative f64 global frequency priors.
        "policy": policy_prior,
        "opponent": opponent_prior,
        "value": {
            "model_type": "l2_logistic_regression",
            "target": "match_win_probability_from_round_end_state",
            "l2": best_val_l2,
            "feature_names": VALUE_FEATURES,
            "means": [round(x, 6) for x in means],
            "stds": [round(x, 6) for x in stds],
            "weights": [round(x, 6) for x in best_w],
            "bias": round(best_b, 6),
        },
        "contextual": {
            "feature_names": CONTEXT_FEATURE_NAMES,
            "policy_l2": policy_l2,
            "opponent_l2": opponent_l2,
            "policy": policy_ctx,
            "opponent": opponent_ctx,
        },
        "dataset": {
            "rows_2386": load_stats["rows_2386"],
            "battles_2386": load_stats["battles_2386"],
            "split_battles": {k: len(v) for k, v in split.items()},
            "split_transitions": {
                "train": len(train_t),
                "val": len(val_t),
                "test": len(test_t),
            },
            "unit_vocab_size": len(vocab),
        },
        "metrics": {
            "policy": policy_metrics,
            "opponent": opponent_metrics,
            "value": value_metrics,
        },
        "rl_suitability": rl_suitability,
    }

    if output_path is not None:
        output_path.parent.mkdir(parents=True, exist_ok=True)
        with output_path.open("w", encoding="utf-8") as fh:
            json.dump(artifact, fh, indent=2, sort_keys=False)
            fh.write("\n")

    return artifact


def main() -> None:
    parser = argparse.ArgumentParser(description="Train Tactibellum offline coaching models (build 2386).")
    parser.add_argument("--corpus", type=pathlib.Path, default=DEFAULT_CORPUS)
    parser.add_argument("--output", type=pathlib.Path, default=DEFAULT_OUTPUT)
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED)
    args = parser.parse_args()

    artifact = run_pipeline(corpus_path=args.corpus, output_path=args.output, seed=args.seed)
    print(json.dumps({"dataset": artifact["dataset"], "metrics": artifact["metrics"]}, indent=2))


if __name__ == "__main__":
    main()
