"""Bounded model-guided acquisition versus random sampling on unseen matches."""

import argparse
import copy
import gzip
import hashlib
import json
import random
import struct
import subprocess
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
import torch
from torch.nn import functional as F
from lab.datasets.synthetic import CORPUS
from lab.training.boards import BoardModel
from lab.training.mechcore import evaluate_predictions

BIN = Path("target/sim/examples")


def key(x):
    sign = -1 if next((v for v in x if v), 0) < 0 else 1
    return hashlib.sha256(
        struct.pack("<91d", *(v * sign if v else 0 for v in x))
    ).digest()


def initial():
    with gzip.open(CORPUS / "synthetic-2386.jsonl.gz") as stream:
        groups = sorted({r["battle"] for r in map(json.loads, stream)})
    random.Random(42).shuffle(groups)
    held = set(groups[: round(0.15 * len(groups))])
    xs, ys, train, test, seen = [], [], [], [], set()
    with gzip.open(CORPUS / "synthetic-2386.jsonl.gz") as stream:
        for i, r in enumerate(map(json.loads, stream)):
            (test if r["battle"] in held else train).append(i)
            xs.append(np.asarray(r["features"], dtype=np.float64))
            seen.add(key(xs[-1]))
            ys.append(r["winner"])
    x = torch.from_numpy(np.asarray(xs, dtype=np.float32))
    scale = x[train].square().mean(0).sqrt().clamp_min(1e-6)
    return x / scale, torch.tensor(ys), scale, train, test, held, seen


def proposals(folder, held, seen, generation):
    # Recreate the publisher's match aliases before choosing any source rounds.
    source = CORPUS / "tournaments-2340.jsonl.gz"
    with gzip.open(source) as stream:
        ids = sorted({r["battle"] for r in map(json.loads, stream)})
    allowed = {mid for i, mid in enumerate(ids) if f"tournament-{i:04}" not in held}
    rng = random.Random(500 + generation)
    with gzip.open(source) as stream:
        lines = [line for line in stream if json.loads(line)["battle"] in allowed]
    path = folder / "rounds.jsonl"
    path.write_bytes(b"".join(rng.sample(lines, 256)))
    out = folder / "proposals.jsonl"
    subprocess.run(
        [
            BIN / "generate_boards",
            "--propose",
            "--workers",
            "2",
            "--seed",
            str(900 + generation),
            "--input",
            path,
            "--out",
            out,
            "--pairs-per-round",
            "12",
        ],
        check=True,
    )
    with out.open() as stream:
        for r in sorted(map(json.loads, stream), key=lambda row: row["index"]):
            if r["battle"] not in allowed or "winner" in r or "damage" in r:
                raise ValueError("invalid candidate")
            k = key(r["features"])
            if k not in seen:
                seen.add(k)
                yield r


def label(row):
    result = subprocess.run(
        [BIN / "label_proposals"], input=json.dumps(row), text=True, capture_output=True
    )
    if result.returncode:
        return {"error": result.stderr, "index": row["index"]}
    return json.loads(result.stdout)


def fit(net, x, y, epochs, lr):
    opt = torch.optim.AdamW(net.parameters(), lr=lr)
    for _ in range(epochs):
        for batch in torch.randperm(len(x)).split(512):
            opt.zero_grad()
            loss = F.binary_cross_entropy_with_logits(
                net(x[batch]).flatten(), (1 + y[batch]) / 2
            )
            loss.backward()
            opt.step()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("--budget", type=int, default=64)
    parser.add_argument("--generations", type=int, default=2)
    args = parser.parse_args()
    args.out.mkdir(parents=True)
    torch.set_num_threads(2)
    torch.manual_seed(42)
    x, y, scale, train, test, held, seen = initial()
    net = BoardModel("mlp", 0).net
    fit(net, x[train], y[train], 8, 0.003)

    @torch.no_grad()
    def score(net):
        metrics = evaluate_predictions(
            net(x[test]).flatten().sigmoid().numpy(), y[test].numpy()
        )
        metrics.pop("calibration_bins")
        return metrics

    report = {
        "train": len(train),
        "held_matches": len(held),
        "initial": score(net),
        "generations": [],
    }
    arms = {"uncertain": net, "random": copy.deepcopy(net)}
    torch.save({"state": net.state_dict(), "scale": scale}, args.out / "initial.pt")
    for generation in range(args.generations):
        folder = args.out / str(generation)
        folder.mkdir()
        pool = list(proposals(folder, held, seen, generation))
        features = (
            torch.tensor([r["features"] for r in pool], dtype=torch.float32) / scale
        )
        with torch.no_grad():
            order = arms["uncertain"](features).flatten().abs().argsort().tolist()
        random_order = random.Random(generation).sample(range(len(pool)), len(pool))
        replay = random.Random(generation).sample(train, 2048)
        row = {"pool": len(pool)}
        for name, model in arms.items():
            ranking = order if name == "uncertain" else random_order
            records, selected, failed = [], [], []
            cursor = 0
            with ThreadPoolExecutor(max_workers=4) as executor:
                while len(records) < args.budget:
                    batch = ranking[cursor : cursor + args.budget - len(records)]
                    if not batch or len(failed) > 16:
                        raise ValueError(
                            f"Unable to settle enough proposals: {failed[:1]}"
                        )
                    cursor += len(batch)
                    for i, result in zip(
                        batch,
                        executor.map(label, [pool[i] for i in batch]),
                        strict=True,
                    ):
                        if "error" in result:
                            failed.append(result)
                        else:
                            selected.append(i)
                            records.append(result)
            row[name + "_failed"] = failed
            for table in ("board", "labels"):
                with (folder / f"{name}.{table}.jsonl").open("x") as stream:
                    for r in records:
                        print(json.dumps(r[table]), file=stream)
            winners = torch.tensor([r["board"]["winner"] for r in records])
            torch.manual_seed(100 + generation)
            fit(
                model,
                torch.cat([x[replay], features[selected]]),
                torch.cat([y[replay], winners]),
                2,
                0.0002,
            )
            row[name] = score(model)
            torch.save(
                {"state": model.state_dict(), "scale": scale}, folder / f"{name}.pt"
            )
        report["generations"].append(row)
        (args.out / "metrics.json").write_text(json.dumps(report, indent=2))
        print(row, flush=True)


if __name__ == "__main__":
    main()
