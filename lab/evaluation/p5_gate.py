"""Prio 5c: Offline imitation/value metrics and Mechcore-2386 rollout gate evaluation."""

import math
from statistics import median

import torch

from ..training.policy_v3 import ACTION_TYPES, ACTION_TYPE_TO_ID, NUM_ACTION_TYPES


def macro_f1(preds: list[int], targets: list[int], num_classes: int = NUM_ACTION_TYPES):
    """Compute Macro-F1 across present classes and per-class F1 dictionary."""
    per_class = {}
    f1s = []
    for c in range(num_classes):
        tp = sum(1 for p, t in zip(preds, targets) if p == c and t == c)
        fp = sum(1 for p, t in zip(preds, targets) if p == c and t != c)
        fn = sum(1 for p, t in zip(preds, targets) if p != c and t == c)
        if tp + fn == 0 and tp + fp == 0:
            continue
        prec = tp / (tp + fp) if (tp + fp) > 0 else 0.0
        rec = tp / (tp + fn) if (tp + fn) > 0 else 0.0
        f1 = (2 * prec * rec / (prec + rec)) if (prec + rec) > 0 else 0.0
        per_class[ACTION_TYPES[c]] = f1
        if tp + fn > 0:
            f1s.append(f1)
    return (sum(f1s) / len(f1s) if f1s else 0.0), per_class


@torch.no_grad()
def evaluate_offline_policy(model, batch: dict, device: str = "cpu") -> dict:
    """Compute 5c offline imitation & value metrics on a pre-packed test split."""
    model.eval()
    b = {k: v.to(device) for k, v in batch.items()}
    out = model(
        b["units"],
        b["global_ctx"],
        b["action_type"],
        b["target_is_board"],
        b["target_id"],
        b["spatial_cands"],
    )

    # 1. Action-type accuracy & Macro-F1 (including EndTurn F1)
    type_mask = b["mask_type"].bool()
    type_logits = out["action_type_logits"].masked_fill(
        ~b["legal_action_types"].bool(), -1e9
    )
    type_preds = type_logits.argmax(dim=-1)[type_mask].cpu().tolist()
    type_true = b["action_type"][type_mask].cpu().tolist()
    type_acc = (
        sum(int(p == t) for p, t in zip(type_preds, type_true)) / len(type_true)
        if type_true
        else 0.0
    )
    m_f1, per_class_f1 = macro_f1(type_preds, type_true)

    # 2. Target Top-1 / Top-3 accuracy per action type (given correct type)
    target_metrics = {}
    for at_idx, at_name in enumerate(ACTION_TYPES):
        sel = b["mask_target"].bool() & (b["action_type"] == at_idx)
        if not sel.any():
            continue
        is_board = bool(b["target_is_board"][sel][0].item())
        if is_board:
            logits = out["board_target_logits"][sel].masked_fill(
                ~b["legal_board_targets"][sel].bool(), -1e9
            )
        else:
            logits = out["catalog_target_logits"][sel].masked_fill(
                ~b["legal_catalog_targets"][sel].bool(), -1e9
            )
        true_t = b["target_id"][sel]
        top1 = (logits.argmax(dim=-1) == true_t).float().mean().item()
        k = min(3, logits.shape[-1])
        top3 = (
            (logits.topk(k, dim=-1).indices == true_t.unsqueeze(-1))
            .any(dim=-1)
            .float()
            .mean()
            .item()
        )
        target_metrics[at_name] = {
            "count": int(sel.sum().item()),
            "top1": top1,
            "top3": top3,
        }

    # 3. Spatial metrics: median distance (m), <=20m, <=40m, rotation accuracy
    sp_sel = b["mask_spatial"].bool()
    if sp_sel.any():
        sp_logits = out["spatial_logits"][sp_sel].masked_fill(
            ~b["legal_spatial"][sp_sel].bool(), -1e9
        )
        pred_idx = sp_logits.argmax(dim=-1)
        true_idx = b["spatial_target"][sp_sel].long()
        cands = b["spatial_cands"][sp_sel]
        row_idx = torch.arange(len(cands), device=device)
        pred_pos = cands[row_idx, pred_idx]
        true_pos = cands[row_idx, true_idx]
        dists = (
            (pred_pos[:, 0] - true_pos[:, 0]).square()
            + (pred_pos[:, 1] - true_pos[:, 1]).square()
        ).sqrt()
        dist_list = dists.cpu().tolist()
        rot_acc = (pred_pos[:, 2].round() == true_pos[:, 2].round()).float().mean().item()
        spatial_metrics = {
            "count": len(dist_list),
            "median_dist_m": median(dist_list),
            "within_20m": sum(1 for d in dist_list if d <= 20.0) / len(dist_list),
            "within_40m": sum(1 for d in dist_list if d <= 40.0) / len(dist_list),
            "rotation_acc": rot_acc,
        }
    else:
        spatial_metrics = {"count": 0}

    # 4. Value metrics: round_win & match_win Brier + Accuracy
    v_sel = b["mask_value"].bool()
    if v_sel.any():
        probs = out["value_logits"][v_sel].sigmoid()
        rw = b["round_win"][v_sel]
        mw = b["match_win"][v_sel]
        value_metrics = {
            "count": int(v_sel.sum().item()),
            "round_win_acc": ((probs[:, 0] >= 0.5).float() == rw).float().mean().item(),
            "round_win_brier": (probs[:, 0] - rw).square().mean().item(),
            "match_win_acc": ((probs[:, 1] >= 0.5).float() == mw).float().mean().item(),
            "match_win_brier": (probs[:, 1] - mw).square().mean().item(),
        }
    else:
        value_metrics = {"count": 0}

    return {
        "action_type": {
            "count": len(type_true),
            "accuracy": type_acc,
            "macro_f1": m_f1,
            "end_turn_f1": per_class_f1.get("end_turn", 0.0),
        },
        "target_by_type": target_metrics,
        "spatial": spatial_metrics,
        "value": value_metrics,
    }


def summarize_rollouts(records: list[dict]) -> dict:
    """Aggregate Mechcore-2386 rollout records for one policy."""
    n = len(records)
    if n == 0:
        return {"rounds": 0}
    wins = sum(1 for r in records if r["hp_delta"] > 0)
    draws = sum(1 for r in records if r["hp_delta"] == 0)
    illegal = sum(1 for r in records if r.get("illegal_or_aborted", False))
    return {
        "rounds": n,
        "win_rate": (wins + 0.5 * draws) / n,
        "mean_hp_delta": sum(r["hp_delta"] for r in records) / n,
        "illegal_or_aborted_rate": illegal / n,
        "supply_utilization": sum(r.get("supply_utilization", 0.0) for r in records) / n,
        "mean_latency_ms": sum(r.get("latency_ms", 0.0) for r in records) / n,
    }


def check_p5_gate(rollout_summary: dict) -> dict:
    """Evaluate the Prio-5 gate before transitioning to Prio 6.

    Gate criteria:
    1. 0% illegal or aborted rollouts for imitation policies.
    2. Best imitation policy beats `tb_actions_generate` on win_rate and mean_hp_delta.
    """
    baseline = rollout_summary["tb_actions_generate"]
    candidates = [
        k
        for k in ("imitation_greedy", "imitation_sampled")
        if k in rollout_summary
    ]
    best_name = max(candidates, key=lambda k: rollout_summary[k]["win_rate"])
    best = rollout_summary[best_name]

    zero_illegal = all(
        math.isclose(rollout_summary[k]["illegal_or_aborted_rate"], 0.0, abs_tol=1e-12)
        for k in candidates
    )
    beats_winrate = best["win_rate"] > baseline["win_rate"]
    beats_hp = best["mean_hp_delta"] > baseline["mean_hp_delta"]
    return {
        "passed": bool(zero_illegal and beats_winrate and beats_hp),
        "best_imitation": best_name,
        "zero_illegal": zero_illegal,
        "win_rate_delta_vs_heuristic": best["win_rate"] - baseline["win_rate"],
        "hp_delta_vs_heuristic": best["mean_hp_delta"] - baseline["mean_hp_delta"],
    }
