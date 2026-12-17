"""Five-fold recorded duel evaluation with fold-local simulator pretraining."""

import argparse
import json
from pathlib import Path

import duckdb
import torch
from sklearn.model_selection import GroupKFold

from ..datasets import tmf
from . import v3

MODELS = ("spatial", "v3", "hybrid")


def groups(root):
    db = duckdb.connect(config={"threads": 2, "memory_limit": "512MB"})
    tmf.register(db, root, "match_meta", view="real", source="local", build="2386")
    tmf.register(
        db, root, "match_meta", view="pilot", source="counterfactual", build="2386"
    )
    # An individual variant can have a fallback seed. Resolve the entire parent group.
    links = db.execute("""
        SELECT hex(p.parent_match_id), list(distinct lower(hex(r.match_id))) FILTER (WHERE r.match_id IS NOT NULL)
        FROM pilot p LEFT JOIN real r USING(match_seed)
        WHERE p.source_build='2386' GROUP BY 1
    """).fetchall()
    if any(not ids or len(ids) != 1 for _, ids in links):
        raise ValueError("unresolved or ambiguous local parent")
    parents = {key: ids[0] for key, ids in links}
    return {
        i: parents[parent] if build == "2386" else parent.lower()
        for i, parent, build in db.execute(
            "SELECT variant_id,hex(parent_match_id),source_build FROM pilot"
        ).fetchall()
    }


def folds(real, parents):
    for train, test in GroupKFold(5).split(real, groups=real):
        held = {real[i] for i in test}
        yield (
            train.tolist(),
            test.tolist(),
            [len(real) + i for i, p in enumerate(parents) if p not in held],
        )


def metrics(pred, truth):
    mask = truth != 0
    return dict(
        n=len(truth),
        decisive=int(mask.sum()),
        accuracy=float(((pred[mask, 0] >= 0) == (truth[mask] > 0)).float().mean()),
        brier=float((pred[:, 0].sigmoid() - (truth.sign() + 1) / 2).square().mean()),
        hp_mae=float((pred[:, 1] - truth).abs().mean() * 1000),
    )


def fidelity(keys, builds, work):
    fights = {}
    for path in (work / "cv").glob("*.fights"):
        with path.open() as stream:
            for r in map(json.loads, stream):
                fights[r["id"], r["round"]] = r["delta"]
    report = {}
    for build in sorted(set(builds)):
        rows = [
            (hp, fights[mid, r])
            for (mid, r, hp, _), b in zip(keys, builds)
            if b == build
        ]
        report[build] = dict(
            n=len(rows),
            accuracy=sum((a > 0) - (a < 0) == (b > 0) - (b < 0) for a, b in rows)
            / len(rows),
            hp_mae=sum(abs(a - b) for a, b in rows) / len(rows),
        )
    return report


def wins(model, base):
    return (
        model["accuracy"] > base["accuracy"]
        and model["brier"] < base["brier"]
        and model["hp_mae"] < base["hp_mae"]
    )


def pilot_parents(root):
    db = duckdb.connect(config={"threads": 2, "memory_limit": "512MB"})
    tmf.register(
        db, root, "match_meta", source="counterfactual", build="2386"
    )
    rows = db.execute(
        "SELECT lower(hex(match_id)), lower(hex(parent_match_id)) FROM match_meta"
    ).fetchall()
    db.close()
    return {mid: parent for mid, parent in rows}


def pure_folds(parents):
    for train, test in GroupKFold(5).split(range(len(parents)), groups=parents):
        yield train.tolist(), test.tolist()


def pure(root, boards, output):
    torch.set_num_threads(4)
    data = v3.load(root, True, all_pilot=True)
    keys = list(data)
    links = pilot_parents(root)
    parents = [links[mid] for mid, *_ in keys]
    with boards.open() as stream:
        syn = {r["index"]: r["features"] for r in map(json.loads, stream)}
    f = torch.tensor([syn[index] for _, _, _, index in keys], dtype=torch.float32)
    hp = torch.tensor([key[2] for key in keys], dtype=torch.float32) / 1000
    raw = torch.nn.utils.rnn.pad_sequence(
        [torch.tensor(v, dtype=torch.float32) for v in data.values()],
        batch_first=True,
    )
    ids = raw[:, :, 0].long()
    oof = {m: torch.empty(len(keys), 2) for m in MODELS}
    device = "cuda" if torch.cuda.is_available() else "cpu"
    report = {"rows": len(keys), "matches": len(set(parents)), "folds": []}
    for fold, (train, test) in enumerate(pure_folds(parents)):
        vocab = torch.unique(ids[train])
        u = raw.clone()
        u[:, :, 0] = torch.where(
            ids == 0, 0, (ids.unsqueeze(-1) == vocab).long().argmax(-1) + 1
        )
        result = {
            "fold": fold,
            "train": len(train),
            "test_matches": len({parents[i] for i in test}),
        }
        for model in MODELS:
            pred = v3.run(
                model,
                (u, f, hp),
                (train, [], test),
                train,
                len(vocab) + 1,
                5,
                device,
                staged=True,
            )
            if not torch.isfinite(pred).all():
                raise ValueError("nonfinite prediction")
            oof[model][test] = pred
            result[model] = metrics(pred, hp[test])
            print(fold, model, result[model], flush=True)
        report["folds"].append(result)
        output.write_text(json.dumps(report, indent=2))
    report["overall"] = {m: metrics(oof[m], hp) for m in MODELS}
    report["joint_wins"] = {
        m: sum(wins(r[m], r["spatial"]) for r in report["folds"]) for m in MODELS[1:]
    }
    output.write_text(json.dumps(report, indent=2, allow_nan=False))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("boards", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--pure", action="store_true")
    parser.add_argument("--work", type=Path, default=None)
    args = parser.parse_args()
    if args.pure:
        pure(args.root, args.boards, args.output)
        return
    root = args.root
    work = args.work or root
    torch.set_num_threads(4)
    data = {}
    builds = []
    for build in ("2386", "2379"):
        rows = v3.load(root, False, build=build)
        data.update(rows)
        builds.extend([build] * len(rows))
    real = [k[0] for k in data]
    report = {
        "fidelity": fidelity(data, builds, work),
        "matches": len(set(real)),
        "folds": [],
    }
    print(report, flush=True)
    links = groups(root)
    pilot = v3.load(root, True, all_pilot=True)
    parents = [links[k[3]] for k in pilot]
    data.update(pilot)
    with (work / "cv/features.jsonl").open() as stream:
        obs = {(r["id"], r["round"]): r["features"] for r in map(json.loads, stream)}
    with args.boards.open() as stream:
        syn = {r["index"]: r["features"] for r in map(json.loads, stream)}
    f = torch.tensor(
        [obs[mid, r] if i is None else syn[i] for mid, r, hp, i in data],
        dtype=torch.float32,
    )
    hp = torch.tensor([k[2] for k in data], dtype=torch.float32) / 1000
    raw = torch.nn.utils.rnn.pad_sequence(
        [torch.tensor(v, dtype=torch.float32) for v in data.values()], batch_first=True
    )
    ids = raw[:, :, 0].long()
    oof = {m: torch.empty(len(real), 2) for m in MODELS}
    device = "cuda" if torch.cuda.is_available() else "cpu"
    for fold, (train, test, pre) in enumerate(folds(real, parents)):
        vocab = torch.unique(ids[train + pre])
        u = raw.clone()
        u[:, :, 0] = torch.where(
            ids == 0, 0, (ids.unsqueeze(-1) == vocab).long().argmax(-1) + 1
        )
        result = {
            "fold": fold,
            "train": len(train),
            "pre": len(pre),
            "test_matches": len({real[i] for i in test}),
        }
        for model in MODELS:
            pred = v3.run(
                model,
                (u, f, hp),
                (train, [], test),
                pre,
                len(vocab) + 1,
                5,
                device,
                staged=True,
            )
            if not torch.isfinite(pred).all():
                raise ValueError("nonfinite prediction")
            oof[model][test] = pred
            result[model] = metrics(pred, hp[test])
            print(fold, model, result[model], flush=True)
        report["folds"].append(result)
        args.output.write_text(json.dumps(report, indent=2))
    report["overall"] = {m: metrics(oof[m], hp[: len(real)]) for m in MODELS}
    report["by_build"] = {}
    for b in sorted(set(builds)):
        idx = [i for i, x in enumerate(builds) if x == b]
        report["by_build"][b] = {m: metrics(oof[m][idx], hp[idx]) for m in MODELS}
    report["joint_wins"] = {
        m: sum(wins(r[m], r["spatial"]) for r in report["folds"]) for m in MODELS[1:]
    }
    args.output.write_text(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
