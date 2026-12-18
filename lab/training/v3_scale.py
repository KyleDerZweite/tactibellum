"""Prio 5a: Scalable multi-task Board-Encoder v3 & Hybrid v3 training on TMF 0.4.

Supports:
- Pre-packed tensor archive export (`--pack-out`) for fast RAM/Colab loading.
- Automatic mixed precision (`bfloat16` when supported, else `float16` + GradScaler on CUDA).
- Per-epoch checkpointing and resume (`--save-dir`, `--resume`).
- Dual benchmark evaluation:
  - Benchmark A: `source=local` test split vs `grbr_ground_truth`.
  - Benchmark B: `source=tournament` test split vs `mechcore_2386`.
"""

import argparse
from contextlib import nullcontext
import copy
import json
from pathlib import Path
import random
import time

import torch
from torch import nn
from torch.nn import functional as F

from ..datasets import tmf
from .mechcore import evaluate_predictions
from .v3 import KINDS, SLOTS, Encoder, add_effects, augment_spatial, transform

# Extended width: v3 WIDTH (24 + 2*SLOTS = 56) + 1 column for remaining_hp_ratio.
# Last two columns: [-2] = survived (-1 if missing), [-1] = remaining_hp_ratio (-1 if missing).
SCALE_WIDTH = 25 + 2 * SLOTS
SPATIAL_BASE_DIM = 15  # 10 aggregate stat diffs + 5 spatial moment diffs


def amp_setup(device: str):
    """Return (autocast_ctx_factory, grad_scaler, amp_dtype_name) for device."""
    dev = torch.device(device)
    if dev.type == "cuda" and torch.cuda.is_available():
        if torch.cuda.is_bf16_supported():
            return (
                lambda: torch.amp.autocast("cuda", dtype=torch.bfloat16),
                torch.amp.GradScaler("cuda", enabled=False),
                "bfloat16",
            )
        return (
            lambda: torch.amp.autocast("cuda", dtype=torch.float16),
            torch.amp.GradScaler("cuda", enabled=True),
            "float16",
        )
    return (
        nullcontext,
        torch.amp.GradScaler("cpu", enabled=False),
        "float32",
    )


def transform_scale(u: torch.Tensor, flip: bool, swap: bool) -> torch.Tensor:
    """Apply 4x board symmetry to SCALE_WIDTH tensors (preserving last 2 label cols)."""
    # Reuse v3.transform on the first WIDTH-1 cols + survived, then reattach hp_ratio.
    base = transform(u[:, :, :-1], flip, swap)
    return torch.cat([base, u[:, :, -1:]], dim=-1)


def compute_spatial_features(u: torch.Tensor) -> torch.Tensor:
    """Compute antisymmetric spatial + aggregate features directly from board tensors.

    Returns shape [N, SPATIAL_BASE_DIM]. Under seat swap, all features negate except
    the last one (x*y) which has even parity under seat swap and odd parity under x-flip,
    matching `v3.augment_spatial`.
    """
    valid = u[:, :, 0] != 0
    squad = (u[:, :, 21] == 0) & valid
    side_sign = (1.0 - 2.0 * u[:, :, 1]) * squad.float()

    # 10 aggregate stat differences (blue - red)
    agg = torch.stack(
        [
            squad.float(),
            u[:, :, 8].clamp_min(0).log1p() / 5.0,  # eff_total_hp
            u[:, :, 9].clamp_min(0).log1p() / 5.0,  # eff_unit_hp
            u[:, :, 10].clamp_min(0).log1p() / 5.0,  # model_count
            u[:, :, 11].clamp_min(0).log1p() / 5.0,  # eff_dps
            u[:, :, 14].clamp_min(0).log1p() / 5.0,  # supply_value
            u[:, :, 5],  # is_air
            u[:, :, 6],  # can_hit_air
            u[:, :, 7],  # can_hit_ground
            u[:, :, 19] / 9.0,  # level
        ],
        dim=-1,
    )
    agg_diff = (agg * side_sign.unsqueeze(-1)).sum(dim=1)

    # 5 spatial moments matching v3.spatial: |x|, |y|, x^2, y^2, x*y
    x = u[:, :, 2] * (1.0 - 2.0 * u[:, :, 1]) * squad.float() / 300.0
    y = u[:, :, 3] * squad.float() / 300.0
    moments = torch.stack([x.abs(), y.abs(), x.square(), y.square(), x * y], dim=-1)
    moment_diff = (moments * side_sign.unsqueeze(-1)).sum(dim=1)
    return torch.cat([agg_diff, moment_diff], dim=1)


def load_partition(
    root: Path,
    *,
    source: str,
    evaluator: str,
    split: str,
    limit: int | None = None,
):
    """Load one (source, evaluator, split) partition from canonical TMF 0.4 corpus."""
    import duckdb

    db = duckdb.connect(config={"threads": 4, "memory_limit": "2GB"})
    tables = (
        "board_units",
        "match_meta",
        "round_outcomes",
        "board_effects",
        "board_context",
    )
    for name in tables:
        ev = evaluator if name == "round_outcomes" else None
        tmf.register(db, root, name, source=source, evaluator=ev, split=split)

    has_unit_outcomes = bool(
        tmf.paths(root, "unit_outcomes", source=source, evaluator=evaluator)
    )
    if has_unit_outcomes:
        tmf.register(
            db,
            root,
            "unit_outcomes",
            source=source,
            evaluator=evaluator,
            split=split,
        )
        uo_join = (
            "LEFT JOIN unit_outcomes u USING(match_id, round, evaluator, squad_uid)"
        )
        uo_cols = "u.survived, u.remaining_hp_ratio"
    else:
        uo_join = ""
        uo_cols = "NULL AS survived, NULL AS remaining_hp_ratio"

    mode_filter = "AND m.mode = '1v1'" if source == "local" else ""
    rows = db.execute(
        f"""
        SELECT hex(b.match_id), b.round, o.hp_delta,
               b.unit_id, b.side, b.x, b.y, b.eff_range, b.is_air, b.can_hit_air,
               b.can_hit_ground, b.eff_total_hp, b.eff_unit_hp, b.model_count,
               b.eff_dps, b.eff_splash_radius, b.eff_speed, b.supply_value,
               b.footprint_w, b.footprint_h, b.rotated, b.position_known,
               b.level, b.special_flag_mask, {uo_cols}
        FROM board_units b
        JOIN match_meta m USING(match_id)
        JOIN round_outcomes o USING(match_id, round)
        {uo_join}
        WHERE b.phase = 'pre_combat'
          AND o.evaluator = '{evaluator}'
          {mode_filter}
        ORDER BY b.match_id, b.round, b.squad_uid
        """
    ).fetchall()

    grouped = {}
    for mid, rnd, hp, *unit in rows:
        survived = -1.0 if unit[-2] is None else float(int(unit[-2]))
        hp_ratio = -1.0 if unit[-1] is None else float(unit[-1])
        core = list(unit[:-2])
        # Pad between special_flag_mask (idx 20) and labels (idx -2, -1)
        # v3 layout: 0..20 (21 cols), 21=kind, 22=radius, 23..23+2*SLOTS-1=mods, -2=survived, -1=hp_ratio
        pad = [0.0] * (SCALE_WIDTH - len(core) - 2)
        row = core + pad + [survived, hp_ratio]
        key = (mid.lower(), int(rnd), int(hp))
        if limit is not None and key not in grouped and len(grouped) >= limit:
            continue
        grouped.setdefault(key, []).append(row)

    # Attach board_context + board_effects using the same layout as v3.add_effects
    if grouped:
        lookup = {(mid, r): units for (mid, r, _hp), units in grouped.items()}
        seen = set()
        for mid, r, side, buffs, actions, spells in db.execute(
            """
            SELECT lower(hex(match_id)), round, side, tower_upgrades, tower_actions, global_spells
            FROM board_context WHERE phase = 'pre_combat'
            """
        ).fetchall():
            if (mid, r) not in lookup:
                continue
            if side not in (0, 1):
                continue
            seen.add((mid, r, side))
            from .v3 import context_ids

            ids = context_ids(buffs, actions, spells)
            start = 23 + side * SLOTS
            lookup[mid, r][0][start : start + len(ids)] = ids

        for mid, r, side, kind, eid, x, y, radius, hp_e, w, h in db.execute(
            """
            SELECT lower(hex(match_id)), round, side, kind, effect_id, x, y, radius,
                   hp_or_energy, footprint_w, footprint_h
            FROM board_effects WHERE phase = 'pre_combat'
            ORDER BY match_id, round, effect_uid
            """
        ).fetchall():
            if (mid, r) not in lookup or kind not in KINDS:
                continue
            row = [0.0] * SCALE_WIDTH
            row[:4] = [-float(eid), float(side), float(x or 0.0), float(y or 0.0)]
            row[8] = float(hp_e or 0.0)
            row[15:17] = [float(w or 0.0), float(h or 0.0)]
            row[18] = 1.0
            row[21:23] = [float(KINDS.index(kind)), float(radius or 0.0)]
            row[-2] = -1.0
            row[-1] = -1.0
            lookup[mid, r].append(row)

    db.close()
    return grouped


def _grouped_to_tensors(grouped: dict, source_id: int):
    if not grouped:
        return (
            torch.zeros(0, 1, SCALE_WIDTH, dtype=torch.float32),
            torch.zeros(0, dtype=torch.float32),
            torch.zeros(0, dtype=torch.int8),
        )
    hp = torch.tensor([k[2] for k in grouped], dtype=torch.float32) / 1000.0
    units = nn.utils.rnn.pad_sequence(
        [torch.tensor(v, dtype=torch.float32) for v in grouped.values()],
        batch_first=True,
    )
    src = torch.full((len(grouped),), source_id, dtype=torch.int8)
    return units, hp, src


def _concat_parts(parts):
    non_empty = [p for p in parts if len(p[1]) > 0]
    if not non_empty:
        return (
            torch.zeros(0, 1, SCALE_WIDTH, dtype=torch.float32),
            torch.zeros(0, dtype=torch.float32),
            torch.zeros(0, dtype=torch.int8),
        )
    max_len = max(p[0].shape[1] for p in non_empty)
    padded = []
    for u, hp, src in non_empty:
        if u.shape[1] < max_len:
            u = F.pad(u, (0, 0, 0, max_len - u.shape[1]))
        padded.append((u, hp, src))
    return (
        torch.cat([p[0] for p in padded], dim=0),
        torch.cat([p[1] for p in padded], dim=0),
        torch.cat([p[2] for p in padded], dim=0),
    )


def _remap_vocab(units: torch.Tensor, vocab: torch.Tensor) -> torch.Tensor:
    if len(units) == 0:
        return units
    u = units.clone()
    ids = u[:, :, 0].long()
    # Map known IDs to 1..len(vocab), unknown non-zero to 0 (or UNK=len(vocab)+1)
    unk = len(vocab) + 1
    matches = ids.unsqueeze(-1) == vocab
    found = matches.any(dim=-1)
    mapped = matches.long().argmax(dim=-1) + 1
    u[:, :, 0] = torch.where(ids == 0, 0, torch.where(found, mapped, unk)).float()
    return u


def pack_corpus(root: Path, out_path: Path | None = None, *, limit: int | None = None):
    """Pack canonical TMF 0.4 corpus into a single RAM-ready tensor dictionary."""
    t0 = time.time()
    parts = {}
    for split in ("train", "val", "test"):
        loc = load_partition(
            root,
            source="local",
            evaluator="grbr_ground_truth",
            split=split,
            limit=limit,
        )
        tourn = load_partition(
            root,
            source="tournament",
            evaluator="mechcore_2386",
            split=split,
            limit=limit,
        )
        parts[f"{split}_local"] = _grouped_to_tensors(loc, source_id=1)
        parts[f"{split}_tournament"] = _grouped_to_tensors(tourn, source_id=0)

    train_u, train_hp, train_src = _concat_parts(
        [parts["train_tournament"], parts["train_local"]]
    )
    train_ids = train_u[:, :, 0].long()
    vocab = torch.unique(train_ids[train_ids != 0])

    packed = {
        "vocab": vocab,
        "vocab_size": int(len(vocab) + 2),  # 0=pad, 1..V=known, V+1=unk
        "splits": {},
        "metadata": {
            "root": str(root),
            "scale_width": SCALE_WIDTH,
            "spatial_dim": SPATIAL_BASE_DIM,
            "pack_seconds": round(time.time() - t0, 2),
        },
    }

    all_splits = {
        "train": (train_u, train_hp, train_src),
        "val_local": parts["val_local"],
        "val_tournament": parts["val_tournament"],
        "test_local": parts["test_local"],
        "test_tournament": parts["test_tournament"],
    }
    for name, (u, hp, src) in all_splits.items():
        u_mapped = _remap_vocab(u, vocab)
        sp = compute_spatial_features(u) if len(u) else torch.zeros(0, SPATIAL_BASE_DIM)
        packed["splits"][name] = {
            "units": u_mapped,
            "spatial": sp,
            "hp": hp,
            "source": src,
        }

    # Compute normalization scale for spatial features from train only
    train_sp = packed["splits"]["train"]["spatial"]
    sp_scale = (
        train_sp.square().mean(0).sqrt().clamp_min(1e-6)
        if len(train_sp)
        else torch.ones(SPATIAL_BASE_DIM)
    )
    packed["spatial_scale"] = sp_scale

    if out_path is not None:
        out_path.parent.mkdir(parents=True, exist_ok=True)
        torch.save(packed, out_path)
    return packed


class SpatialMLP(nn.Module):
    """Bias-free antisymmetric Spatial MLP baseline."""

    def __init__(self, in_dim: int = SPATIAL_BASE_DIM):
        super().__init__()
        self.net = nn.Sequential(
            nn.Linear(in_dim, 32, bias=False),
            nn.Tanh(),
            nn.Linear(32, 16, bias=False),
            nn.Tanh(),
            nn.Linear(16, 2, bias=False),
        )

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return self.net(x)


class MultiTaskEncoder(nn.Module):
    """Board-Encoder v3 with multi-task heads (winner, hp_delta, survived, hp_ratio)."""

    def __init__(self, vocab_size: int, width: int = 64, dropout: float = 0.15):
        super().__init__()
        self.width = width
        self.encoder = Encoder(vocab_size, width=width, dropout=dropout)
        self.hp_ratio = nn.Linear(width, 1)

    def encode_tokens(self, u: torch.Tensor):
        """Return (context_and_pooled [B, 4*W], token_repr [B, T, W])."""
        enc = self.encoder
        ids = u[:, :, 0].long()
        valid = ids != 0
        stats = u[:, :, 1:20].clone()
        stats[:, :, 1:4] /= 300
        stats[:, :, 7:16] = stats[:, :, 7:16].log1p() / 5
        flags = (u[:, :, 20, None].long() >> torch.arange(5, device=u.device)) & 1
        z = enc.stats(stats) + 0.15 * (enc.unit(ids) + enc.special(flags.float()))
        z = z + 0.15 * enc.kind(u[:, :, 21].long())
        # Context modifiers live at 23 : 23 + 2*SLOTS
        mods = u[:, 0, 23 : 23 + 2 * SLOTS].long().reshape(len(u), 2, SLOTS)
        context = enc.global_projection(enc.modifier(mods).sum(2).flatten(1))
        z = torch.cat([enc.context + 0.15 * context[:, None], z], 1)
        from .v3 import geometry

        bias = F.pad(enc.bias(geometry(u[:, :, :-1])).permute(0, 3, 1, 2), (1, 0, 1, 0))
        bias = bias.masked_fill(
            F.pad(~valid, (1, 0))[:, None, None, :], -torch.inf
        ).flatten(0, 1)
        for layer in enc.layers:
            q = layer.norm1(z)
            attention = layer.self_attn(q, q, q, attn_mask=bias, need_weights=False)[0]
            z = z + layer.dropout1(attention)
            hidden = layer.activation(layer.linear1(layer.norm2(z)))
            z = z + layer.dropout2(layer.linear2(layer.dropout(hidden)))
        blue, red = [
            (z[:, 1:] * (valid & (u[:, :, 1] == s)).unsqueeze(-1)).sum(1) / 10
            for s in (0, 1)
        ]
        pooled = torch.cat([z[:, 0], blue, red, blue - red], 1)
        return pooled, z[:, 1:]

    def forward(self, u: torch.Tensor):
        pooled, tokens = self.encode_tokens(u)
        out = self.encoder.head(pooled)
        surv = self.encoder.survive(tokens).squeeze(-1)
        ratio = self.hp_ratio(tokens).squeeze(-1)
        return out, surv, ratio


class HybridV3(nn.Module):
    """Spatial MLP + 0.25 * MultiTaskEncoder residual."""

    def __init__(
        self,
        vocab_size: int,
        spatial_dim: int = SPATIAL_BASE_DIM,
        width: int = 64,
        dropout: float = 0.15,
    ):
        super().__init__()
        self.mlp = SpatialMLP(spatial_dim)
        self.encoder = MultiTaskEncoder(vocab_size, width=width, dropout=dropout)

    def forward(self, u: torch.Tensor, x: torch.Tensor):
        residual, surv, ratio = self.encoder(u)
        return self.mlp(x) + 0.25 * residual, surv, ratio


def build_model(kind: str, vocab_size: int, width: int = 64, dropout: float = 0.15):
    if kind == "spatial":
        return SpatialMLP(SPATIAL_BASE_DIM)
    if kind == "v3":
        return MultiTaskEncoder(vocab_size, width=width, dropout=dropout)
    if kind == "hybrid":
        return HybridV3(vocab_size, SPATIAL_BASE_DIM, width=width, dropout=dropout)
    raise ValueError(f"Unknown model kind: {kind}")


@torch.no_grad()
def evaluate_split(model, kind: str, split_data: dict, sp_scale: torch.Tensor, device: str, batch_size: int = 64):
    """Evaluate a model on one split, returning Accuracy, Brier, HP-MAE, and survival metrics."""
    model.eval()
    units = split_data["units"]
    hp = split_data["hp"]
    sp = split_data["spatial"] / sp_scale
    n = len(hp)
    if n == 0:
        return {"count": 0}

    preds = []
    surv_correct = 0
    surv_total = 0
    ratio_abs_err = 0.0
    ratio_total = 0

    for i in range(0, n, batch_size):
        sl = slice(i, i + batch_size)
        if kind == "spatial":
            out = model(sp[sl].to(device)).cpu()
        else:
            u = units[sl]
            max_w = max(1, int((u[:, :, 0] != 0).sum(1).max()))
            u = u[:, :max_w].to(device)
            if kind == "hybrid":
                out, surv, ratio = model(u, sp[sl].to(device))
            else:
                out, surv, ratio = model(u)
            out = out.cpu()
            surv = surv.cpu()
            ratio = ratio.cpu()
            u_cpu = units[sl, :max_w]
            s_mask = (u_cpu[:, :, 0] != 0) & (u_cpu[:, :, -2] >= 0)
            if s_mask.any():
                surv_correct += int(
                    ((surv[s_mask] > 0).float() == u_cpu[:, :, -2][s_mask]).sum()
                )
                surv_total += int(s_mask.sum())
            r_mask = (u_cpu[:, :, 0] != 0) & (u_cpu[:, :, -1] >= 0)
            if r_mask.any():
                ratio_abs_err += float(
                    (ratio[r_mask].sigmoid() - u_cpu[:, :, -1][r_mask]).abs().sum()
                )
                ratio_total += int(r_mask.sum())
        preds.append(out)

    all_out = torch.cat(preds, dim=0)
    metrics = evaluate_predictions(all_out[:, 0].sigmoid().numpy(), hp.sign().numpy())
    metrics["count"] = n
    metrics["hp_mae"] = float((all_out[:, 1] - hp).abs().mean() * 1000.0)
    if surv_total > 0:
        metrics["surv_acc"] = surv_correct / surv_total
    if ratio_total > 0:
        metrics["hp_ratio_mae"] = ratio_abs_err / ratio_total
    return metrics


def train_model(
    kind: str,
    packed: dict,
    *,
    epochs: int = 12,
    batch_size: int = 32,
    lr: float = 1e-3,
    weight_decay: float = 0.02,
    width: int = 64,
    dropout: float = 0.15,
    local_weight: float = 1.0,
    device: str = "cpu",
    save_dir: Path | None = None,
    resume: bool = False,
    max_steps: int | None = None,
    seed: int = 42,
):
    """Train one model (`spatial`, `v3`, or `hybrid`) with AMP and checkpoint resume."""
    torch.manual_seed(seed)
    rng = random.Random(seed)
    vocab_size = packed["vocab_size"]
    sp_scale = packed["spatial_scale"]
    train_data = packed["splits"]["train"]
    val_tourn = packed["splits"]["val_tournament"]
    val_local = packed["splits"]["val_local"]
    test_local = packed["splits"]["test_local"]
    test_tourn = packed["splits"]["test_tournament"]

    model = build_model(kind, vocab_size, width=width, dropout=dropout).to(device)
    opt = torch.optim.AdamW(model.parameters(), lr=lr, weight_decay=weight_decay)
    amp_ctx, scaler, amp_dtype = amp_setup(device)

    start_epoch = 0
    best_val = float("inf")
    best_state = copy.deepcopy(model.state_dict())
    best_epoch = 0

    ckpt_path = save_dir / f"checkpoint_{kind}.pt" if save_dir else None
    best_path = save_dir / f"best_{kind}.pt" if save_dir else None
    if save_dir:
        save_dir.mkdir(parents=True, exist_ok=True)
    if resume and ckpt_path and ckpt_path.exists():
        ckpt = torch.load(ckpt_path, map_location=device, weights_only=False)
        model.load_state_dict(ckpt["model"])
        opt.load_state_dict(ckpt["optimizer"])
        if "scaler" in ckpt and scaler.is_enabled():
            scaler.load_state_dict(ckpt["scaler"])
        start_epoch = ckpt["epoch"]
        best_val = ckpt["best_val"]
        best_epoch = ckpt["best_epoch"]
        best_state = ckpt["best_state"]

    train_u = train_data["units"]
    train_sp = train_data["spatial"] / sp_scale
    train_hp = train_data["hp"]
    train_src = train_data["source"]
    n_train = len(train_hp)
    lengths = (train_u[:, :, 0] != 0).sum(1).tolist() if n_train else []

    steps_done = 0
    for epoch in range(start_epoch, epochs):
        model.train()
        order = list(range(n_train))
        rng.shuffle(order)
        if kind != "spatial":
            # Bucket by board length to minimize padding waste
            order.sort(key=lambda i: lengths[i])
            chunks = [order[i : i + batch_size] for i in range(0, n_train, batch_size)]
            rng.shuffle(chunks)
        else:
            sp_bs = max(batch_size * 4, 128)
            chunks = [order[i : i + sp_bs] for i in range(0, n_train, sp_bs)]

        for chunk in chunks:
            if max_steps is not None and steps_done >= max_steps:
                break
            idx = torch.tensor(chunk, dtype=torch.long)
            target = train_hp[idx].to(device)
            weights = torch.where(
                train_src[idx].to(device) == 1,
                torch.tensor(local_weight, device=device),
                torch.tensor(1.0, device=device),
            )
            opt.zero_grad(set_to_none=True)
            with amp_ctx():
                if kind == "spatial":
                    agg = augment_spatial(train_sp[idx].to(device))
                    target_aug = torch.cat([target, target, -target, -target])
                    w_aug = weights.repeat(4)
                    out = model(agg)
                    aux_surv = 0.0
                    aux_ratio = 0.0
                else:
                    u = train_u[idx]
                    max_w = max(1, int((u[:, :, 0] != 0).sum(1).max()))
                    u = u[:, :max_w].to(device)
                    u_aug = torch.cat(
                        [
                            transform_scale(u, a, b)
                            for b in (False, True)
                            for a in (False, True)
                        ]
                    )
                    target_aug = torch.cat([target, target, -target, -target])
                    w_aug = weights.repeat(4)
                    if kind == "hybrid":
                        agg = augment_spatial(train_sp[idx].to(device))
                        out, surv, ratio = model(u_aug, agg)
                    else:
                        out, surv, ratio = model(u_aug)
                    s_mask = (u_aug[:, :, 0] != 0) & (u_aug[:, :, -2] >= 0)
                    aux_surv = (
                        F.binary_cross_entropy_with_logits(
                            surv[s_mask], u_aug[:, :, -2][s_mask]
                        )
                        if s_mask.any()
                        else 0.0
                    )
                    r_mask = (u_aug[:, :, 0] != 0) & (u_aug[:, :, -1] >= 0)
                    aux_ratio = (
                        F.mse_loss(ratio[r_mask].sigmoid(), u_aug[:, :, -1][r_mask])
                        if r_mask.any()
                        else 0.0
                    )

                bce = F.binary_cross_entropy_with_logits(
                    out[:, 0], (target_aug.sign() + 1.0) / 2.0, reduction="none"
                )
                huber = F.smooth_l1_loss(out[:, 1], target_aug, reduction="none")
                loss = (
                    ((bce + 0.5 * huber) * w_aug).mean()
                    + 0.2 * aux_surv
                    + 0.1 * aux_ratio
                )

            if scaler.is_enabled():
                scaler.scale(loss).backward()
                scaler.unscale_(opt)
                nn.utils.clip_grad_norm_(model.parameters(), 1.0)
                scaler.step(opt)
                scaler.update()
            else:
                loss.backward()
                nn.utils.clip_grad_norm_(model.parameters(), 1.0)
                opt.step()
            steps_done += 1

        # Validation score on tournament val (large) + local val
        val_m = evaluate_split(model, kind, val_tourn, sp_scale, device)
        val_score = val_m.get("brier", 1.0) + 0.0005 * val_m.get("hp_mae", 1000.0)
        if val_score < best_val:
            best_val = val_score
            best_state = copy.deepcopy(model.state_dict())
            best_epoch = epoch + 1

        if ckpt_path:
            torch.save(
                {
                    "kind": kind,
                    "vocab_size": vocab_size,
                    "width": width,
                    "dropout": dropout,
                    "spatial_scale": sp_scale,
                    "vocab": packed["vocab"],
                    "epoch": epoch + 1,
                    "best_val": best_val,
                    "best_epoch": best_epoch,
                    "model": model.state_dict(),
                    "best_state": best_state,
                    "optimizer": opt.state_dict(),
                    "scaler": scaler.state_dict() if scaler.is_enabled() else None,
                },
                ckpt_path,
            )

        if max_steps is not None and steps_done >= max_steps:
            break

    model.load_state_dict(best_state)
    if best_path:
        torch.save(
            {
                "kind": kind,
                "vocab_size": vocab_size,
                "width": width,
                "dropout": dropout,
                "spatial_scale": sp_scale,
                "vocab": packed["vocab"],
                "best_epoch": best_epoch,
                "state_dict": best_state,
            },
            best_path,
        )

    return {
        "kind": kind,
        "amp_dtype": amp_dtype,
        "best_epoch": best_epoch,
        "val_local": evaluate_split(model, kind, val_local, sp_scale, device),
        "val_tournament": evaluate_split(model, kind, val_tourn, sp_scale, device),
        "benchmark_a_local": evaluate_split(model, kind, test_local, sp_scale, device),
        "benchmark_b_tournament": evaluate_split(
            model, kind, test_tourn, sp_scale, device
        ),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--root",
        type=Path,
        default=Path.home() / ".local/share/tactibellum/corpus",
        help="Canonical TMF 0.4 corpus root",
    )
    parser.add_argument("--pack-in", type=Path, help="Load pre-packed .pt archive")
    parser.add_argument("--pack-out", type=Path, help="Save pre-packed .pt archive")
    parser.add_argument(
        "--pack-only", action="store_true", help="Only export pre-packed archive"
    )
    parser.add_argument(
        "--models",
        nargs="+",
        choices=["spatial", "v3", "hybrid"],
        default=["spatial", "v3", "hybrid"],
    )
    parser.add_argument("--epochs", type=int, default=12)
    parser.add_argument("--batch-size", type=int, default=32)
    parser.add_argument("--width", type=int, default=64)
    parser.add_argument("--dropout", type=float, default=0.15)
    parser.add_argument("--lr", type=float, default=1e-3)
    parser.add_argument("--local-weight", type=float, default=1.0)
    parser.add_argument(
        "--device", default="cuda" if torch.cuda.is_available() else "cpu"
    )
    parser.add_argument("--save-dir", type=Path, help="Checkpoint output directory")
    parser.add_argument(
        "--resume", action="store_true", help="Resume from latest checkpoint"
    )
    parser.add_argument("--smoke", action="store_true", help="Fast local smoke run")
    parser.add_argument("--max-steps", type=int, help="Cap training steps per model")
    parser.add_argument("--limit", type=int, help="Limit boards per partition when packing")
    args = parser.parse_args()

    if args.smoke:
        args.epochs = min(args.epochs, 2)
        args.max_steps = args.max_steps or 10

    if args.pack_in and args.pack_in.exists():
        packed = torch.load(args.pack_in, map_location="cpu", weights_only=False)
    else:
        packed = pack_corpus(args.root, args.pack_out, limit=args.limit)

    if args.pack_only:
        summary = {
            k: len(v["hp"]) for k, v in packed["splits"].items()
        }
        print(json.dumps({"packed": str(args.pack_out), "counts": summary}, indent=2))
        return

    report = {
        "counts": {k: len(v["hp"]) for k, v in packed["splits"].items()},
        "models": {},
    }
    for kind in args.models:
        report["models"][kind] = train_model(
            kind,
            packed,
            epochs=args.epochs,
            batch_size=args.batch_size,
            lr=args.lr,
            width=args.width,
            dropout=args.dropout,
            local_weight=args.local_weight,
            device=args.device,
            save_dir=args.save_dir,
            resume=args.resume,
            max_steps=args.max_steps,
        )
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
