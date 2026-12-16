"""Offline Board V2 pilot. Run with python -m lab.training.boards FILE."""

import argparse
import copy
import gzip
import json
import random
import time

import torch
from torch import nn
from torch.nn import functional as F

from lab.training.mechcore import evaluate_predictions


def split(rows):
    rng = random.Random(42)
    events = sorted({r["event"] for r in rows if r["event"]})
    rng.shuffle(events)
    held = set(events[: round(len(events) * 0.15)])
    test = {r["battle"] for r in rows if r["event"] in held}
    groups = sorted({r["battle"] for r in rows} - test)
    rng.shuffle(groups)
    val = set(groups[: round(len(groups) * 0.15)])
    if not held:
        test.update(groups[-max(1, round(len(groups) * 0.15)) :])
    else:
        local_ids = {r["battle"] for r in rows if not r["event"]}
        local = [g for g in groups if g in local_ids and g not in val]
        test.update(local[: round(len(local) * 0.18)])
    return [
        [
            i
            for i, r in enumerate(rows)
            if (2 if r["battle"] in test else 1 if r["battle"] in val else 0) == k
        ]
        for k in range(3)
    ]


def armies(row):
    return [row["layout"][s]["units"] for s in ("blue", "red")]


def modifiers(row, j, unit):
    side = row["layout"][("blue", "red")[j]]
    return (
        [
            "tech:" + unit["name"] + ":" + name
            for name in side.get("techs", {}).get(unit["name"], [])
        ]
        + ["item:" + name for name in unit.get("equipments", [])]
        + ["officer:" + name for name in side.get("officers", [])]
    )


def encode(rows, train, device):
    names = sorted({u["name"] for i in train for side in armies(rows[i]) for u in side})
    names.extend(
        sorted(
            {
                name
                for i in train
                for j, side in enumerate(armies(rows[i]))
                for u in side
                for name in modifiers(rows[i], j, u)
            }
        )
    )
    slots = max(
        len(modifiers(r, j, u))
        for r in rows
        for j, side in enumerate(armies(r))
        for u in side
    )
    vocab = {name: i + 2 for i, name in enumerate(names)}
    width = max(len(side) for r in rows for side in armies(r))
    tokens = torch.zeros(len(rows), 2, width, 5 + slots)
    for i, r in enumerate(rows):
        for j, side in enumerate(armies(r)):
            if not side:
                raise ValueError("Empty army")
            tokens[i, j, : len(side)] = torch.tensor(
                [
                    [
                        vocab.get(u["name"], 1),
                        u.get("level", 1),
                        u["position"]["x"] / 300,
                        (1 - 2 * j) * u["position"]["y"] / 300,
                        float(u.get("rotated", False)),
                        *[vocab.get(name, 1) for name in mods],
                        *([0] * (slots - len(mods))),
                    ]
                    for u in side
                    for mods in [modifiers(r, j, u)]
                ]
            )
    x = torch.tensor([r["features"] for r in rows], dtype=torch.float32)
    coords = tokens[:, :, :, 2:4]
    spatial = torch.cat(
        [coords.abs(), coords.square(), coords.prod(-1, keepdim=True)], -1
    ).sum(2)
    x = torch.cat([x, spatial[:, 0] - spatial[:, 1]], 1)
    x = x / x[train].square().mean(0).sqrt().clamp_min(1e-8)
    y = torch.tensor([(r["winner"] + 1) / 2 for r in rows])
    return x.to(device), tokens.to(device), y.to(device), len(names) + 2


class BoardModel(nn.Module):
    def __init__(self, kind, size):
        super().__init__()
        self.kind = kind
        if kind in ("mlp", "spatial"):
            self.net = nn.Sequential(
                nn.Linear(91 if kind == "mlp" else 96, 32, bias=False),
                nn.Tanh(),
                nn.Linear(32, 16, bias=False),
                nn.Tanh(),
                nn.Linear(16, 1, bias=False),
            )
            return
        self.unit = nn.Embedding(size, 12, padding_idx=0)
        self.mods = nn.Embedding(size, 8, padding_idx=0)
        self.phi = nn.Sequential(nn.Linear(24, 32), nn.GELU(), nn.Linear(32, 32))
        if kind == "transformer":
            self.encoder = nn.TransformerEncoderLayer(
                32, 4, 64, dropout=0, batch_first=True
            )
            self.cross = nn.MultiheadAttention(32, 4, batch_first=True)
        self.score = nn.Sequential(nn.Linear(32, 32), nn.GELU(), nn.Linear(32, 1))

    def forward(self, x, t):
        if self.kind in ("mlp", "spatial"):
            return self.net(x[:, :91] if self.kind == "mlp" else x).flatten()
        t = t.flatten(0, 1)
        ids = t[:, :, 0].long()
        pad = ids == 0
        z = self.phi(
            torch.cat(
                [self.unit(ids), t[:, :, 1:5], self.mods(t[:, :, 5:].long()).sum(2)], -1
            )
        )
        if self.kind == "transformer":
            z = self.encoder(z, src_key_padding_mask=pad)
            other = torch.arange(len(z), device=z.device) ^ 1
            z = (
                z
                + self.cross(
                    z,
                    z[other],
                    z[other],
                    key_padding_mask=pad[other],
                    need_weights=False,
                )[0]
            )
        scores = self.score(z.masked_fill(pad.unsqueeze(-1), 0).sum(1)).reshape(-1, 2)
        return scores[:, 0] - scores[:, 1]


def benchmark(kind, data, parts, rows, epochs):
    torch.manual_seed(42)
    x, t, y, size = data
    train, val, test = [torch.tensor(p, device=x.device) for p in parts]
    model = BoardModel(kind, size).to(x.device)
    opt = torch.optim.AdamW(model.parameters(), lr=0.003)
    best = float("inf")
    for epoch in range(epochs):
        model.train()
        for b in train[torch.randperm(len(train), device=x.device)].split(128):
            opt.zero_grad()
            loss = F.binary_cross_entropy_with_logits(model(x[b], t[b]), y[b])
            loss.backward()
            opt.step()
        model.eval()
        with torch.no_grad():
            loss = F.binary_cross_entropy_with_logits(
                model(x[val], t[val]), y[val]
            ).item()
            if loss < best:
                best = loss
                state = copy.deepcopy(model.state_dict())
                selected = epoch + 1
    model.load_state_dict(state)
    with torch.inference_mode():
        a, b = x[test], t[test]
        p = model(a, b).sigmoid().cpu().numpy()
        timings = {}
        for n in (1, min(128, len(test))):
            model(a[:n], b[:n]).cpu()
            start = time.perf_counter()
            for _ in range(30):
                model(a[:n], b[:n]).cpu()
            elapsed = (time.perf_counter() - start) / 30
            timings[str(n)] = {"ms": elapsed * 1000, "boards_s": n / elapsed}
    w = (2 * y[test] - 1).cpu().numpy()
    result = evaluate_predictions(p, w)
    result.update(epoch=selected, timing=timings)
    for key in ("source_build", "round", "event"):
        groups = {}
        for i, j in enumerate(parts[2]):
            groups.setdefault(str(rows[j][key]), []).append(i)
        result[key] = {
            k: evaluate_predictions(p[idx], w[idx]) for k, idx in groups.items()
        }
    return result


def main():
    import sys

    if sys.argv[1:2] == ["v3"]:
        from . import v3

        del sys.argv[1]
        return v3.main()
    parser = argparse.ArgumentParser()
    parser.add_argument("path")
    parser.add_argument("--epochs", type=int, default=15)
    parser.add_argument(
        "--device", default="cuda" if torch.cuda.is_available() else "cpu"
    )
    args = parser.parse_args()
    torch.set_num_threads(4)
    with (gzip.open if args.path.endswith(".gz") else open)(args.path, "rt") as stream:
        rows = sorted(map(json.loads, stream), key=lambda r: r["index"])
    if (
        len({r["index"] for r in rows}) != len(rows)
        or len({r["engine"] for r in rows}) != 1
    ):
        raise ValueError("Expected one run with unique indices")
    for r in rows:
        a, b = r["damage"]
        if (
            r["schema"] != 2
            or r["build"] != "2386"
            or r["winner"] != (b > a) - (a > b)
            or len(r["features"]) != 91
        ):
            raise ValueError(f"Invalid record {r['index']}")
    parts = split(rows)
    data = encode(rows, parts[0], args.device)
    if not torch.isfinite(data[0]).all() or not all(parts):
        raise ValueError("Invalid features or empty split")
    report = {
        "device": args.device,
        "rows": list(map(len, parts)),
        "matches": [len({rows[i]["battle"] for i in p}) for p in parts],
    }
    for kind in ("mlp", "spatial", "sets", "transformer"):
        report[kind] = benchmark(kind, data, parts, rows, args.epochs)
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
