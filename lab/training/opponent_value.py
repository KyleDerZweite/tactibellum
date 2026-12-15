"""Phase 7 offline opponent and value evaluation (Python stdlib only).

Evaluates opponent next-buy, deployment-zone, no-purchase vs saving, and
match-win value models on build-2386 episodes with a leak-free battle split,
optional action masking where supported, prior/HP baselines, and an explicit
evaluation gate.
"""

from __future__ import annotations

import collections
import math
import pathlib
from typing import Any

from lab.coach import episodes, pipeline

ZONES: tuple[str, ...] = ("front", "middle", "back", "flank")


def _zone_from_unit(unit: dict[str, Any]) -> str | None:
    if "x" not in unit or "y" not in unit:
        return None
    x = float(unit["x"])
    y = abs(float(unit["y"]))
    if abs(x) > 300.0:
        return "flank"
    if y <= 110.0:
        return "front"
    if y <= 210.0:
        return "middle"
    return "back"


def _summarize_obs_side(side: dict[str, Any]) -> dict[str, Any]:
    units = side.get("units") or []
    unit_counts: dict[str, int] = collections.Counter()
    zone_counts: dict[str, int] = collections.Counter()
    total_level = 0
    total_techs = 0
    for u in units:
        uid = str(u.get("unit_id", ""))
        if uid.isdigit():
            unit_counts[uid] += 1
        total_level += int(u.get("level", 1))
        total_techs += len(u.get("tech_ids") or [])
        z = _zone_from_unit(u)
        if z is not None:
            zone_counts[z] += 1
    n_units = len(units)
    return {
        "hp": float(side.get("hp", 0.0)),
        "army": float(side.get("army", 0.0)),
        "n_units": n_units,
        "avg_level": (total_level / n_units) if n_units > 0 else 1.0,
        "total_techs": total_techs,
        "unit_counts": dict(unit_counts),
        "zone_counts": {z: zone_counts.get(z, 0) for z in ZONES},
    }


def classify_purchase_activity(target: dict[str, Any], economy_verified: bool = False) -> str:
    """Distinguish purchases, non-buy spend/actions, and pass/saving candidates.

    Without verified economy state (`economy_verified=False`), a round with no
    purchases and no other non-finish actions is classified as `saving_candidate`
    rather than confirmed saving.
    """
    if not target.get("no_purchase", False):
        return "purchase"
    other_actions = [a for a in (target.get("actions") or []) if a != "finish"]
    if other_actions:
        return "no_purchase_other_actions"
    return "saving_verified" if economy_verified else "saving_candidate"


def _index_prev_unlocked(battles: list[list[dict[str, Any]]]) -> dict[tuple[int, int, str], set[str]]:
    """Map (battle_idx, next_round, seat) -> round-r unlocked unit IDs (no future leakage)."""
    index: dict[tuple[int, int, str], set[str]] = {}
    for battle_idx, battle in enumerate(battles):
        for prev_row, cur_row in zip(battle, battle[1:]):
            if int(cur_row["round"]) != int(prev_row["round"]) + 1:
                continue
            players = (prev_row.get("snapshot") or {}).get("players") or {}
            next_round = int(cur_row["round"])
            for seat in ("0", "1"):
                p = players.get(seat)
                if not p:
                    continue
                unlocked = {str(u) for u in (p.get("unlocked_units") or []) if str(u).isdigit()}
                index[(battle_idx, next_round, seat)] = unlocked
    return index


def _value_features(record: dict[str, Any], own: dict[str, Any], opp: dict[str, Any]) -> list[float]:
    hp_sum = max(own["hp"] + opp["hp"], 1.0)
    return [
        min(float(record["round"]) / 10.0, 1.5),
        (own["hp"] - opp["hp"]) / 2000.0,
        (own["hp"] / hp_sum) - 0.5,
        (own["army"] - opp["army"]) / 2000.0,
        (own["n_units"] - opp["n_units"]) / 10.0,
        own["avg_level"] - opp["avg_level"],
        (own["total_techs"] - opp["total_techs"]) / 5.0,
    ]


def _build_examples(
    battles: list[list[dict[str, Any]]],
    seed: int = pipeline.DEFAULT_SEED,
) -> tuple[list[dict[str, Any]], dict[str, set[int]], dict[str, int]]:
    counts: collections.Counter[str] = collections.Counter()
    unlocked_idx = _index_prev_unlocked(battles)
    splits = pipeline.split_by_battle(len(battles), seed=seed)
    battle_to_split = {
        b_idx: name for name, members in splits.items() for b_idx in members
    }

    examples: list[dict[str, Any]] = []
    for rec in episodes.episodes(battles, counts):
        b_idx = int(rec["episode"])
        split = battle_to_split.get(b_idx, rec["split"])
        own = _summarize_obs_side(rec["observation"]["own"])
        opp = _summarize_obs_side(rec["observation"]["opponent"])
        opp_seat = "1" if rec["seat"] == "0" else "0"
        opp_unlocked = unlocked_idx.get((b_idx, int(rec["round"]), opp_seat), set())

        opp_target = rec["targets"]["opponent"]
        buys = [
            {"unit": str(b["unit"]), "zone": b.get("zone")}
            for b in (opp_target.get("buys") or [])
            if b.get("unit") is not None and str(b["unit"]).isdigit()
        ]
        econ_verified = bool((rec.get("transition") or {}).get("economy_verified", False))
        activity = classify_purchase_activity(opp_target, economy_verified=econ_verified)

        examples.append(
            {
                "battle_idx": b_idx,
                "split": split,
                "round": int(rec["round"]),
                "seat": rec["seat"],
                "own": own,
                "opp": opp,
                "opp_unlocked": opp_unlocked,
                "opp_buys": buys,
                "opp_buy_units": [b["unit"] for b in buys],
                "opp_no_purchase": bool(opp_target.get("no_purchase", False)),
                "opp_activity": activity,
                "economy_verified": econ_verified,
                "value_features": _value_features(rec, own, opp),
                "match_win": rec["targets"]["match_win"],
            }
        )
    return examples, splits, dict(counts)


def apply_action_mask(scores: dict[str, float], legal_actions: set[str] | None) -> dict[str, float]:
    """Zero out disallowed actions when a non-empty legal mask is provided."""
    if not legal_actions:
        return dict(scores)
    return {k: (v if k in legal_actions else 0.0) for k, v in scores.items()}


def _buy_context_features(ex: dict[str, Any], uid: str) -> list[float]:
    r = ex["round"]
    early = 1.0 if r <= 3 else 0.0
    mid = 1.0 if 4 <= r <= 6 else 0.0
    late = 1.0 if r >= 7 else 0.0
    opp_has = min(ex["opp"]["unit_counts"].get(uid, 0), 4) / 4.0
    own_has = min(ex["own"]["unit_counts"].get(uid, 0), 4) / 4.0
    is_unlocked = 1.0 if uid in ex["opp_unlocked"] else 0.0
    hp_diff = (ex["opp"]["hp"] - ex["own"]["hp"]) / 2000.0
    return [early, mid, late, opp_has, own_has, is_unlocked, hp_diff]


def _zone_features(ex: dict[str, Any], uid: str) -> list[float]:
    r = ex["round"]
    early = 1.0 if r <= 3 else 0.0
    mid = 1.0 if 4 <= r <= 6 else 0.0
    late = 1.0 if r >= 7 else 0.0
    opp_n = max(ex["opp"]["n_units"], 1)
    own_n = max(ex["own"]["n_units"], 1)
    opp_z = [ex["opp"]["zone_counts"][z] / opp_n for z in ZONES]
    own_z = [ex["own"]["zone_counts"][z] / own_n for z in ZONES]
    opp_has = min(ex["opp"]["unit_counts"].get(uid, 0), 4) / 4.0
    hp_diff = (ex["opp"]["hp"] - ex["own"]["hp"]) / 2000.0
    return [early, mid, late, *opp_z, *own_z, opp_has, hp_diff]


def _no_purchase_features(ex: dict[str, Any]) -> list[float]:
    r = ex["round"]
    return [
        min(r / 10.0, 1.5),
        (ex["opp"]["hp"] - ex["own"]["hp"]) / 2000.0,
        (ex["opp"]["army"] - ex["own"]["army"]) / 2000.0,
        ex["opp"]["n_units"] / 10.0,
        ex["opp"]["total_techs"] / 5.0,
    ]


def _fit_buy_prior(train_ex: list[dict[str, Any]], vocab: list[str], alpha: float = 0.5) -> dict[str, float]:
    counts: collections.Counter[str] = collections.Counter()
    total = 0
    for ex in train_ex:
        for uid in ex["opp_buy_units"]:
            if uid in vocab:
                counts[uid] += 1
                total += 1
    denom = float(total) + alpha * max(len(vocab), 1)
    return {uid: round((counts.get(uid, 0) + alpha) / denom, 8) for uid in vocab}


def _evaluate_buy_ranker(
    examples: list[dict[str, Any]],
    vocab: list[str],
    score_fn: Any,
    use_mask: bool = False,
) -> dict[str, float]:
    if not vocab:
        return {"n": 0, "top1_hit": 0.0, "recall_at_3": 0.0, "recall_at_5": 0.0, "recall_at_8": 0.0, "mrr": 0.0, "brier": 0.0}
    n_eval = 0
    hit1 = rec3 = rec5 = rec8 = mrr_sum = brier_sum = 0.0
    brier_cnt = 0
    for ex in examples:
        targets = set(ex["opp_buy_units"])
        if not targets:
            continue
        n_eval += 1
        raw_scores = {uid: float(score_fn(ex, uid)) for uid in vocab}
        if use_mask and ex["opp_unlocked"]:
            scores = apply_action_mask(raw_scores, ex["opp_unlocked"])
        else:
            scores = raw_scores
        ranked = sorted(vocab, key=lambda u: (-scores[u], int(u)))
        if use_mask and ex["opp_unlocked"]:
            ranked = [uid for uid in ranked if uid in ex["opp_unlocked"]]
        if ranked and ranked[0] in targets:
            hit1 += 1.0
        rec3 += len(targets.intersection(ranked[:3])) / len(targets)
        rec5 += len(targets.intersection(ranked[:5])) / len(targets)
        rec8 += len(targets.intersection(ranked[:8])) / len(targets)
        for rank_idx, uid in enumerate(ranked, start=1):
            if uid in targets:
                mrr_sum += 1.0 / rank_idx
                break
        for uid in vocab:
            y = 1.0 if uid in targets else 0.0
            brier_sum += (scores[uid] - y) ** 2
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


def _fit_buy_contextual(
    train_ex: list[dict[str, Any]],
    val_ex: list[dict[str, Any]],
    vocab: list[str],
) -> tuple[dict[str, dict[str, Any]], float]:
    best_l2 = 4.0
    best_mrr = -1.0
    best_models: dict[str, dict[str, Any]] = {}
    for l2 in (1.0, 4.0, 12.0):
        models: dict[str, dict[str, Any]] = {}
        for uid in vocab:
            xs = [_buy_context_features(ex, uid) for ex in train_ex]
            ys = [1 if uid in ex["opp_buy_units"] else 0 for ex in train_ex]
            w, b = pipeline.fit_l2_logistic(xs, ys, l2=l2, lr=0.2, epochs=100)
            models[uid] = {"weights": [round(v, 6) for v in w], "bias": round(b, 6)}
        val_m = _evaluate_buy_ranker(
            val_ex,
            vocab,
            lambda ex, u, m=models: pipeline.sigmoid(
                m[u]["bias"] + sum(wj * xj for wj, xj in zip(m[u]["weights"], _buy_context_features(ex, u)))
            ),
        )
        if val_m["mrr"] > best_mrr:
            best_mrr = val_m["mrr"]
            best_l2 = l2
            best_models = models
    return best_models, best_l2


def _zone_samples(examples: list[dict[str, Any]]) -> list[tuple[list[float], str]]:
    samples: list[tuple[list[float], str]] = []
    for ex in examples:
        for b in ex["opp_buys"]:
            z = b.get("zone")
            if z in ZONES:
                samples.append((_zone_features(ex, b["unit"]), z))
    return samples


def _evaluate_zone_model(
    samples: list[tuple[list[float], str]],
    probs_fn: Any,
) -> dict[str, float]:
    n = len(samples)
    if n == 0:
        return {"n": 0, "accuracy": 0.0, "top2_accuracy": 0.0, "log_loss": 0.0, "brier": 0.0}
    correct = 0
    top2 = 0
    ll = 0.0
    brier = 0.0
    eps = 1e-7
    for x, target_z in samples:
        probs = probs_fn(x)
        ranked = sorted(ZONES, key=lambda z: (-probs[z], ZONES.index(z)))
        if ranked[0] == target_z:
            correct += 1
        if target_z in ranked[:2]:
            top2 += 1
        p_t = min(max(probs[target_z], eps), 1.0 - eps)
        ll -= math.log(p_t)
        brier += sum((probs[z] - (1.0 if z == target_z else 0.0)) ** 2 for z in ZONES) / len(ZONES)
    return {
        "n": n,
        "accuracy": round(correct / n, 4),
        "top2_accuracy": round(top2 / n, 4),
        "log_loss": round(ll / n, 4),
        "brier": round(brier / n, 4),
    }


def _fit_zone_model(
    train_samples: list[tuple[list[float], str]],
    val_samples: list[tuple[list[float], str]],
) -> tuple[dict[str, dict[str, Any]], float]:
    if not train_samples:
        empty = {z: {"weights": [], "bias": 0.0} for z in ZONES}
        return empty, 1.0
    xs_train = [x for x, _ in train_samples]
    best_l2 = 4.0
    best_ll = float("inf")
    best_models: dict[str, dict[str, Any]] = {}
    for l2 in (1.0, 4.0, 12.0):
        models: dict[str, dict[str, Any]] = {}
        for z in ZONES:
            ys = [1 if tz == z else 0 for _, tz in train_samples]
            w, b = pipeline.fit_l2_logistic(xs_train, ys, l2=l2, lr=0.2, epochs=120)
            models[z] = {"weights": [round(v, 6) for v in w], "bias": round(b, 6)}
        val_m = _evaluate_zone_model(val_samples, lambda x, m=models: _predict_zone_probs(x, m))
        score_ll = val_m["log_loss"] if val_samples else 0.0
        if score_ll < best_ll:
            best_ll = score_ll
            best_l2 = l2
            best_models = models
    return best_models, best_l2


def _predict_zone_probs(x: list[float], models: dict[str, dict[str, Any]]) -> dict[str, float]:
    raw: dict[str, float] = {}
    for z in ZONES:
        m = models[z]
        z_val = m["bias"] + sum(wj * xj for wj, xj in zip(m["weights"], x))
        raw[z] = pipeline.sigmoid(z_val)
    total = sum(raw.values())
    if total <= 0.0:
        return {z: 1.0 / len(ZONES) for z in ZONES}
    return {z: raw[z] / total for z in ZONES}


def _evaluate_gate(
    splits: dict[str, set[int]],
    opp_metrics: dict[str, dict[str, float]],
    zone_metrics: dict[str, dict[str, float]],
    value_metrics: dict[str, dict[str, float]],
) -> dict[str, Any]:
    disjoint = (
        len(splits["train"] & splits["val"]) == 0
        and len(splits["train"] & splits["test"]) == 0
        and len(splits["val"] & splits["test"]) == 0
    )
    non_empty = all(len(splits[k]) > 0 for k in ("train", "val", "test"))

    opp_ctx = opp_metrics["contextual_logistic"]
    opp_uni = opp_metrics["baseline_uniform"]
    opp_pri = opp_metrics["baseline_global_prior"]

    z_ctx = zone_metrics["contextual_logistic"]
    z_uni = zone_metrics["baseline_uniform"]
    z_pri = zone_metrics["baseline_global_prior"]

    v_mod = value_metrics["l2_logistic"]
    v_con = value_metrics["baseline_constant_0.5"]
    v_hp = value_metrics["baseline_hp_lead"]

    checks = {
        "leak_free_split": disjoint and non_empty,
        "opponent_beats_uniform": opp_ctx["n"] > 0 and opp_ctx["mrr"] >= opp_uni["mrr"],
        "opponent_beats_prior": opp_ctx["n"] > 0 and opp_ctx["recall_at_3"] > opp_pri["recall_at_3"] and opp_ctx["brier"] < opp_pri["brier"],
        "zone_beats_uniform": z_ctx["n"] > 0 and z_ctx["log_loss"] <= z_uni["log_loss"],
        "zone_beats_prior": z_ctx["n"] > 0 and z_ctx["log_loss"] <= z_pri["log_loss"],
        "value_beats_constant": v_mod["n"] > 0 and v_mod["log_loss"] <= v_con["log_loss"],
        "value_beats_hp_baseline": v_mod["n"] > 0 and v_mod["log_loss"] < v_hp["log_loss"] and v_mod["brier"] < v_hp["brier"],
    }
    reasons = [name for name, ok in checks.items() if not ok]
    return {
        "passed": all(checks.values()),
        "checks": checks,
        "failed_checks": reasons,
    }


def run(input_path: pathlib.Path, *, seed: int = pipeline.DEFAULT_SEED) -> dict[str, Any]:
    """Run Phase 7 offline opponent and value evaluation on a build-2386 corpus."""
    corpus_path = pathlib.Path(input_path)
    battles, load_stats = pipeline.load_2386_battles(corpus_path)
    examples, splits, episode_counts = _build_examples(battles, seed=seed)

    train_ex = [ex for ex in examples if ex["split"] == "train"]
    val_ex = [ex for ex in examples if ex["split"] == "val"]
    test_ex = [ex for ex in examples if ex["split"] == "test"]

    vocab = sorted(
        {
            uid
            for ex in train_ex
            for uid in (
                list(ex["own"]["unit_counts"].keys())
                + list(ex["opp"]["unit_counts"].keys())
                + ex["opp_buy_units"]
            )
            if uid.isdigit()
        },
        key=int,
    )

    # 1. No-purchase vs saving distinction.
    activity_counts = {
        split_name: dict(collections.Counter(ex["opp_activity"] for ex in split_rows))
        for split_name, split_rows in (("train", train_ex), ("val", val_ex), ("test", test_ex))
    }
    np_train_x = [_no_purchase_features(ex) for ex in train_ex]
    np_train_y = [1 if ex["opp_no_purchase"] else 0 for ex in train_ex]
    np_test_x = [_no_purchase_features(ex) for ex in test_ex]
    np_test_y = [1 if ex["opp_no_purchase"] else 0 for ex in test_ex]
    np_prior_rate = (sum(np_train_y) / len(np_train_y)) if np_train_y else 0.0
    np_w, np_b = pipeline.fit_l2_logistic(np_train_x, np_train_y, l2=2.0, lr=0.15, epochs=150) if np_train_x else ([], 0.0)
    no_purchase_metrics = {
        "baseline_prior": pipeline.binary_metrics([np_prior_rate] * len(np_test_y), np_test_y),
        "l2_logistic": pipeline.binary_metrics(pipeline.predict_logistic_probs(np_test_x, np_w, np_b), np_test_y),
    }

    # 2. Opponent next-buy model + action masking diagnostics.
    opp_prior = _fit_buy_prior(train_ex, vocab)
    opp_ctx, opp_l2 = _fit_buy_contextual(train_ex, val_ex, vocab)
    uniform_buy_score = 1.0 / max(len(vocab), 1)

    def _ctx_buy_score(ex: dict[str, Any], uid: str) -> float:
        m = opp_ctx[uid]
        return pipeline.sigmoid(
            m["bias"] + sum(wj * xj for wj, xj in zip(m["weights"], _buy_context_features(ex, uid)))
        )

    unlocked_present = sum(1 for ex in test_ex if ex["opp_unlocked"])
    buys_total = sum(len(ex["opp_buy_units"]) for ex in test_ex)
    buys_in_unlocked = sum(
        1 for ex in test_ex for uid in ex["opp_buy_units"] if uid in ex["opp_unlocked"]
    )
    # Select mask behavior on training data only. A deployment can unlock new units.
    mask_supported = bool(train_ex) and all(
        ex["opp_unlocked"] and set(ex["opp_buy_units"]) <= ex["opp_unlocked"] for ex in train_ex
    )

    opponent_buy_metrics = {
        "baseline_uniform": _evaluate_buy_ranker(test_ex, vocab, lambda _ex, _u: uniform_buy_score),
        "baseline_global_prior": _evaluate_buy_ranker(test_ex, vocab, lambda _ex, u: opp_prior[u]),
        "contextual_logistic": _evaluate_buy_ranker(test_ex, vocab, _ctx_buy_score, use_mask=False),
        "contextual_logistic_masked": _evaluate_buy_ranker(test_ex, vocab, _ctx_buy_score, use_mask=mask_supported),
    }

    # 3. Opponent deployment zone model.
    z_train = _zone_samples(train_ex)
    z_val = _zone_samples(val_ex)
    z_test = _zone_samples(test_ex)
    z_counts = collections.Counter(tz for _, tz in z_train)
    z_denom = float(len(z_train)) + 0.5 * len(ZONES)
    z_prior = {z: (z_counts.get(z, 0) + 0.5) / z_denom for z in ZONES}
    z_uniform = {z: 1.0 / len(ZONES) for z in ZONES}
    zone_models, zone_l2 = _fit_zone_model(z_train, z_val)
    zone_metrics = {
        "baseline_uniform": _evaluate_zone_model(z_test, lambda _x: z_uniform),
        "baseline_global_prior": _evaluate_zone_model(z_test, lambda _x: z_prior),
        "contextual_logistic": _evaluate_zone_model(z_test, lambda x: _predict_zone_probs(x, zone_models)),
    }

    # 4. Match-win value model + HP & constant baselines.
    val_train = [ex for ex in train_ex if ex["match_win"] is not None]
    val_val = [ex for ex in val_ex if ex["match_win"] is not None]
    val_test = [ex for ex in test_ex if ex["match_win"] is not None]

    if val_train:
        x_tr_raw = [ex["value_features"] for ex in val_train]
        y_tr = [int(ex["match_win"]) for ex in val_train]
        x_va_raw = [ex["value_features"] for ex in val_val]
        y_va = [int(ex["match_win"]) for ex in val_val]
        x_te_raw = [ex["value_features"] for ex in val_test]
        y_te = [int(ex["match_win"]) for ex in val_test]

        means, stds = pipeline._standardize_fit(x_tr_raw)
        x_tr = pipeline._standardize_apply(x_tr_raw, means, stds)
        x_va = pipeline._standardize_apply(x_va_raw, means, stds)
        x_te = pipeline._standardize_apply(x_te_raw, means, stds)

        best_val_l2 = 1.0
        best_val_ll = float("inf")
        best_w, best_b = [0.0] * len(x_tr[0]), 0.0
        for l2 in (0.1, 1.0, 5.0, 15.0):
            w, b = pipeline.fit_l2_logistic(x_tr, y_tr, l2=l2, lr=0.15, epochs=250)
            m = pipeline.binary_metrics(pipeline.predict_logistic_probs(x_va, w, b), y_va)
            score_ll = m["log_loss"] if y_va else 0.0
            if score_ll < best_val_ll:
                best_val_ll = score_ll
                best_val_l2 = l2
                best_w, best_b = w, b

        value_probs = pipeline.predict_logistic_probs(x_te, best_w, best_b)
        hp_probs = [pipeline.sigmoid(3.0 * ex["value_features"][1]) for ex in val_test]
        const_probs = [0.5] * len(y_te)
    else:
        best_val_l2 = 1.0
        y_te, value_probs, hp_probs, const_probs = [], [], [], []

    value_metrics = {
        "baseline_constant_0.5": pipeline.binary_metrics(const_probs, y_te),
        "baseline_hp_lead": pipeline.binary_metrics(hp_probs, y_te),
        "l2_logistic": pipeline.binary_metrics(value_probs, y_te),
    }

    gate = _evaluate_gate(splits, opponent_buy_metrics, zone_metrics, value_metrics)

    return {
        "schema": "phase7-eval/v1",
        "build": pipeline.TARGET_BUILD,
        "seed": seed,
        "dataset": {
            "rows_2386": load_stats["rows_2386"],
            "battles_2386": load_stats["battles_2386"],
            "episode_counts": episode_counts,
            "split_battles": {k: len(v) for k, v in splits.items()},
            "split_examples": {"train": len(train_ex), "val": len(val_ex), "test": len(test_ex)},
            "unit_vocab_size": len(vocab),
        },
        "no_purchase_analysis": {
            "economy_verified": any(ex["economy_verified"] for ex in examples),
            "activity_counts": activity_counts,
            "metrics": no_purchase_metrics,
        },
        "action_masking": {
            "zone_legal_set": list(ZONES),
            "unlocked_mask_supported": mask_supported,
            "test_examples_with_unlocked": unlocked_present,
            "test_buy_unlocked_coverage": round(buys_in_unlocked / buys_total, 4) if buys_total else 0.0,
        },
        "models": {
            "opponent_next_buy": {"l2": opp_l2, "metrics": opponent_buy_metrics},
            "opponent_zone": {"l2": zone_l2, "metrics": zone_metrics},
            "value": {"l2": best_val_l2, "metrics": value_metrics},
        },
        "evaluation_gate": gate,
    }
