"""TMF combat encoder. All geometry uses world coordinates in game units."""

import argparse
import copy
import json
import zlib
import random
from pathlib import Path

import torch
from torch import nn
from torch.nn import functional as F
from ..datasets import tmf
from .mechcore import evaluate_predictions


# Columns after squad stats: kind, radius, two context bags, survival label.
SLOTS = 16
WIDTH = 24 + 2 * SLOTS
KINDS = ("squad", "construction", "device", "standing_zone", "targeted_spell")


def context_ids(upgrades, actions, spells):
    values = json.loads(upgrades) + json.loads(actions or "[]")
    values.extend(f"spell:{v}" for v in spells)
    if len(values) > SLOTS:
        raise ValueError("Too many global modifiers")
    return [1 + zlib.crc32(v.encode()) % 4095 for v in values]


def add_effects(db, grouped):
    # Side context travels on the first row only and is read before token pooling.
    lookup = {(mid, r): units for (mid, r, *_), units in grouped.items()}
    seen = set()
    for mid, r, side, buffs, actions, spells in db.execute("""
        SELECT lower(hex(match_id)),round,side,tower_upgrades,tower_actions,global_spells
        FROM board_context WHERE phase='pre_combat'
    """).fetchall():
        if (mid, r) not in lookup:
            continue
        key = mid, r, side
        if key in seen or side not in (0, 1):
            raise ValueError("Invalid side context")
        seen.add(key)
        ids = context_ids(buffs, actions, spells)
        start = 23 + side * SLOTS
        lookup[mid, r][0][start : start + len(ids)] = ids
    if len(seen) != len(lookup) * 2:
        raise ValueError("Incomplete side context")
    for mid, r, side, kind, eid, x, y, radius, hp, w, h in db.execute("""
        SELECT lower(hex(match_id)),round,side,kind,effect_id,x,y,radius,hp_or_energy,
               footprint_w,footprint_h FROM board_effects WHERE phase='pre_combat'
        ORDER BY match_id,round,effect_uid
    """).fetchall():
        if (mid, r) not in lookup:
            continue
        row = [0] * WIDTH
        row[:4] = [-eid, side, x, y]
        row[8] = hp or 0
        row[15:17] = [w or 0, h or 0]
        row[18] = 1
        row[21:23] = [KINDS.index(kind), radius or 0]
        row[-1] = -1
        lookup[mid, r].append(row)


def load(
    root,
    synthetic,
    *,
    build="2386",
    all_pilot=False,
    source=None,
    rounds=None,
    split=None,
):
    import duckdb

    db = duckdb.connect(config={"threads": 2, "memory_limit": "1GB"})
    source = source or ("counterfactual" if synthetic else "local")
    for name in (
        "board_units",
        "match_meta",
        "round_outcomes",
        "unit_outcomes",
        "board_effects",
        "board_context",
    ):
        tmf.register(
            db,
            root,
            name,
            source=source,
            build=build,
            rounds=rounds,
            split=split,
        )
    # Local synthetic parents are salted aliases. Exclude them to prevent real holdout leakage.
    condition = (
        "m.source_build='2.0.0.5.2340' AND starts_with(o.evaluator,'mechcore_')"
        if synthetic
        else "o.evaluator='grbr_ground_truth' AND m.mode='1v1'"
    )
    if synthetic and all_pilot:
        condition = "starts_with(o.evaluator,'mechcore_')"
    rows = db.execute(f"""
        SELECT hex(b.match_id),b.round,o.hp_delta,m.variant_id,
        b.unit_id,b.side,b.x,b.y,b.eff_range,b.is_air,b.can_hit_air,b.can_hit_ground,
        b.eff_total_hp,b.eff_unit_hp,b.model_count,b.eff_dps,b.eff_splash_radius,
        b.eff_speed,b.supply_value,b.footprint_w,b.footprint_h,b.rotated,b.position_known,
        b.level,b.special_flag_mask,u.survived
        FROM board_units b JOIN match_meta m USING(match_id)
        JOIN round_outcomes o USING(match_id,round)
        LEFT JOIN unit_outcomes u USING(match_id,round,evaluator,squad_uid)
        WHERE b.phase='pre_combat' AND {condition}
        ORDER BY b.match_id,b.round,b.squad_uid
    """).fetchall()
    grouped = {}
    for mid, r, hp, index, *unit in rows:
        unit[-1] = -1 if unit[-1] is None else int(unit[-1])
        unit[-1:-1] = [0] * (WIDTH - len(unit))
        grouped.setdefault((mid.lower(), r, hp, index), []).append(unit)
    add_effects(db, grouped)
    db.close()
    return grouped


def prepare(root, boards):
    data = load(root, False)
    real = len(data)
    groups = sorted({k[0] for k in data})
    random.Random(42).shuffle(groups)
    n = round(0.15 * len(groups))
    test, val = set(groups[:n]), set(groups[n : 2 * n])
    split = [[], [], []]
    for i, (mid, *_) in enumerate(data):
        split[2 if mid in test else 1 if mid in val else 0].append(i)
    data.update(load(root, True))
    with (root / "features.jsonl").open() as stream:
        features = {
            (r["id"], r["round"]): r["features"] for r in map(json.loads, stream)
        }
    with boards.open() as stream:
        variants = {r["index"]: r["features"] for r in map(json.loads, stream)}
    f = torch.tensor(
        [
            features[mid, r] if idx is None else variants[idx]
            for mid, r, hp, idx in data
        ],
        dtype=torch.float32,
    )
    hp = torch.tensor([k[2] for k in data], dtype=torch.float32) / 1000
    units = nn.utils.rnn.pad_sequence(
        [torch.tensor(v, dtype=torch.float32) for v in data.values()], batch_first=True
    )
    ids = units[:, :, 0].long()
    vocab = torch.unique(ids[split[0] + list(range(real, len(data)))])
    units[:, :, 0] = torch.where(
        ids == 0, 0, (ids.unsqueeze(-1) == vocab).long().argmax(-1) + 1
    )
    return (units, f, hp), split, list(range(real, len(data))), len(vocab) + 1


def transform(u, flip, swap):
    u = u.clone()
    if flip:
        u[:, :, 2] *= -1
    if swap:
        u[:, :, 1] = (1 - u[:, :, 1]) * (u[:, :, 0] != 0)
        u[:, :, 2:4] *= -1
        u[:, 0, 23:-1] = u[:, 0, 23:-1].roll(SLOTS, dims=-1)
    return u


def geometry(u):
    side, x, y, radius, air, aa, ag = u[:, :, 1:8].unbind(-1)
    dx = x[:, None] - x[:, :, None]
    dy = y[:, None] - y[:, :, None]
    dist = (dx.square() + dy.square()).sqrt()
    same = side[:, :, None] == side[:, None]
    reach = dist - radius[:, :, None]
    target = torch.where(air[:, None].bool(), aa[:, :, None], ag[:, :, None])
    squad = u[:, None, :, 21] == 0
    enemy = ~same & (u[:, None, :, 0] != 0) & squad
    effect_radius = u[:, None, :, 22]
    rank = dist.masked_fill(~enemy, torch.inf).argsort().argsort()
    return torch.stack(
        [
            same,
            dx / 300,
            dy / 300,
            dx.abs() / 300,
            dist / 300,
            reach / 300,
            reach <= 0,
            target * squad,
            enemy / (rank + 1),
            (effect_radius > 0) & (dist <= effect_radius),
        ],
        -1,
    )


class Encoder(nn.Module):
    def __init__(self, size, width=32, dropout=0.0):
        super().__init__()
        self.stats = nn.Linear(19, width)
        self.unit = nn.Embedding(size, width, padding_idx=0)
        self.special = nn.Linear(5, width, bias=False)
        self.context = nn.Parameter(torch.randn(1, 1, width) * 0.02)
        self.kind = nn.Embedding(len(KINDS), width, padding_idx=0)
        self.modifier = nn.Embedding(4096, width, padding_idx=0)
        self.global_projection = nn.Linear(2 * width, width, bias=False)
        self.bias = nn.Linear(10, 4, bias=False)
        self.layers = nn.ModuleList(
            nn.TransformerEncoderLayer(
                width, 4, 2 * width, dropout=dropout, batch_first=True, norm_first=True
            )
            for _ in range(2)
        )
        self.head = nn.Sequential(
            nn.Linear(4 * width, width), nn.GELU(), nn.Linear(width, 2)
        )
        self.survive = nn.Linear(width, 1)

    def forward(self, u):
        ids = u[:, :, 0].long()
        valid = ids != 0
        stats = u[:, :, 1:20].clone()
        stats[:, :, 1:4] /= 300
        stats[:, :, 7:16] = stats[:, :, 7:16].log1p() / 5
        flags = (u[:, :, 20, None].long() >> torch.arange(5, device=u.device)) & 1
        z = self.stats(stats) + 0.15 * (self.unit(ids) + self.special(flags.float()))
        z = z + 0.15 * self.kind(u[:, :, 21].long())
        mods = u[:, 0, 23:-1].long().reshape(len(u), 2, SLOTS)
        context = self.global_projection(self.modifier(mods).sum(2).flatten(1))
        z = torch.cat([self.context + 0.15 * context[:, None], z], 1)
        bias = F.pad(self.bias(geometry(u)).permute(0, 3, 1, 2), (1, 0, 1, 0))
        bias = bias.masked_fill(
            F.pad(~valid, (1, 0))[:, None, None, :], -torch.inf
        ).flatten(0, 1)
        for layer in self.layers:
            # Fused TransformerEncoderLayer inference can treat a continuous
            # geometry bias as a boolean mask. Keep the same pre-norm path in eval.
            q = layer.norm1(z)
            attention = layer.self_attn(q, q, q, attn_mask=bias, need_weights=False)[0]
            z = z + layer.dropout1(attention)
            hidden = layer.activation(layer.linear1(layer.norm2(z)))
            z = z + layer.dropout2(layer.linear2(layer.dropout(hidden)))
        blue, red = [
            (z[:, 1:] * (valid & (u[:, :, 1] == s)).unsqueeze(-1)).sum(1) / 10
            for s in (0, 1)
        ]
        return self.head(torch.cat([z[:, 0], blue, red, blue - red], 1)), self.survive(
            z[:, 1:]
        ).squeeze(-1)


def spatial(u, f):
    squad = u[:, :, 21] == 0
    x = u[:, :, 2] * (1 - 2 * u[:, :, 1]) * squad / 300
    y = u[:, :, 3] * squad / 300
    m = torch.stack([x.abs(), y.abs(), x.square(), y.square(), x * y], -1)
    return torch.cat([f, (m * (1 - 2 * u[:, :, 1, None])).sum(1)], 1)


def augment_spatial(agg):
    # Local x and world y give the final xy difference even parity under seat swap.
    mirrored = agg.clone()
    mirrored[:, -1] *= -1
    return torch.cat([agg, mirrored, -mirrored, -agg])


def run(kind, data, parts, pre, size, epochs, device, *, staged=False):
    from .boards import BoardModel

    torch.manual_seed(42)
    train, val, test = parts
    units, f, hp = data
    baseline = kind == "spatial"
    hybrid = kind == "hybrid"
    if baseline or hybrid:
        net = BoardModel("spatial", size).net
        # Same bias-free 96-32-16 backbone with a second signed damage output.
        net[-1] = nn.Linear(16, 2, bias=False)
        x = spatial(units, f)
        x = x / x[train + pre].square().mean(0).sqrt().clamp_min(1e-6)
    config = (64, 0.25) if staged else (32, 0.0)
    if hybrid:
        net = nn.ModuleDict({"mlp": net, "encoder": Encoder(size, *config)})
    elif not baseline:
        net = Encoder(size, *config)
    net.to(device)
    opt = torch.optim.AdamW(net.parameters(), lr=0.002)
    rng = random.Random(42)

    def step(indices, training):
        target = hp[indices].to(device)
        if baseline:
            out = net(x[indices].to(device))
            aux = 0
        else:
            u = units[indices]
            width = int((u[:, :, 0] != 0).sum(1).max())
            u = u[:, :width].to(device)
            if training:
                u = torch.cat(
                    [transform(u, a, b) for b in (False, True) for a in (False, True)]
                )
                target = torch.cat([target, target, -target, -target])
            if hybrid:
                # The last spatial moment is x*y. Only it changes sign under x reflection.
                agg = x[indices].to(device)
                if training:
                    agg = augment_spatial(agg)
                residual, s = net["encoder"](u)
                out = net["mlp"](agg) + 0.25 * residual
            else:
                out, s = net(u)
            mask = (u[:, :, 0] != 0) & (u[:, :, -1] >= 0)
            aux = (
                F.binary_cross_entropy_with_logits(s[mask], u[:, :, -1][mask])
                if mask.any()
                else 0
            )
        loss = (
            F.binary_cross_entropy_with_logits(out[:, 0], (target.sign() + 1) / 2)
            + 0.5 * F.smooth_l1_loss(out[:, 1], target)
            + 0.2 * aux
        )
        return loss, out

    def fit(indices):
        net.train()
        order = rng.sample(indices, len(indices))
        batch = 128 if baseline else 16
        if staged and not baseline:
            order.sort(key=lambda i: lengths[i])
            chunks = [order[i : i + batch] for i in range(0, len(order), batch)]
            rng.shuffle(chunks)
        else:
            chunks = [order[i : i + batch] for i in range(0, len(order), batch)]
        for chunk in chunks:
            opt.zero_grad()
            loss, _ = step(chunk, True)
            loss.backward()
            nn.utils.clip_grad_norm_(net.parameters(), 1.0)
            opt.step()

    @torch.no_grad()
    def predict(indices):
        net.eval()
        return torch.cat(
            [
                step(indices[i : i + 32], False)[1].cpu()
                for i in range(0, len(indices), 32)
            ]
        )

    if staged:
        lengths = (units[:, :, 0] != 0).sum(1).tolist()
        opt = torch.optim.AdamW(net.parameters(), lr=0.001, weight_decay=0.05)
        for _ in range(3):
            fit(pre)
        opt = torch.optim.AdamW(net.parameters(), lr=0.00015, weight_decay=0.1)
        for _ in range(epochs):
            fit(train)
        return predict(test)
    best = float("inf")
    for epoch in range(epochs):
        if epoch < 2:
            fit(pre)
        fit(train)
        out = predict(val)
        score = F.binary_cross_entropy_with_logits(
            out[:, 0], (hp[val].sign() + 1) / 2
        ) + 0.5 * F.smooth_l1_loss(out[:, 1], hp[val])
        if score.item() < best:
            best = score.item()
            state = copy.deepcopy(net.state_dict())
            selected = epoch + 1
    net.load_state_dict(state)
    out = predict(test)
    metrics = evaluate_predictions(out[:, 0].sigmoid().numpy(), hp[test].sign().numpy())
    metrics.update(
        epoch=selected, hp_mae=float((out[:, 1] - hp[test]).abs().mean() * 1000)
    )
    return metrics


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("boards", type=Path)
    parser.add_argument("--epochs", type=int, default=10)
    parser.add_argument(
        "--device", default="cuda" if torch.cuda.is_available() else "cpu"
    )
    parser.add_argument(
        "--models",
        nargs="+",
        choices=["spatial", "v3", "hybrid"],
        default=["spatial", "v3", "hybrid"],
    )
    args = parser.parse_args()
    torch.set_num_threads(4)
    data, parts, pre, size = prepare(args.root, args.boards)
    report = {"real": list(map(len, parts)), "tournament": len(pre)}
    for kind in args.models:
        report[kind] = run(kind, data, parts, pre, size, args.epochs, args.device)
    print(json.dumps(report, indent=2, allow_nan=False))
