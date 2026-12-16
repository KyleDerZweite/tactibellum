"""Publish deterministic Mechcore winner examples from two completed runs."""

import argparse
from collections import Counter
import gzip
import hashlib
import json
import math
from pathlib import Path
import struct
import tempfile

CORPUS = Path(__file__).resolve().parents[2] / "data/corpus"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def validate(row):
    if (
        type(row["schema"]) is not int
        or row["schema"] != 1
        or row["build"] != "2386"
        or type(row["index"]) is not int
        or row["index"] < 0
        or type(row["round"]) is not int
        or row["round"] < 1
    ):
        raise ValueError("Invalid generator record or build")
    damage = row["damage"]
    if (
        not isinstance(damage, list)
        or len(damage) != 2
        or any(type(d) is not int or d < 0 for d in damage)
    ):
        raise ValueError("Invalid reactor damage")
    blue, red = damage
    if type(row["winner"]) is not int or row["winner"] != (red > blue) - (blue > red):
        raise ValueError("Winner contradicts damage")
    x = row["features"]
    if (
        not isinstance(x, list)
        or len(x) != 91
        or any(type(v) not in (float, int) or not math.isfinite(v) for v in x)
    ):
        raise ValueError("Invalid feature vector")


def consolidate(sources, output):
    # The model only sees x. Treat -x with swapped seats as the same input.
    examples = {}
    conflicts = set()
    counts = Counter()
    sources_report = {}
    for source, path, archive in sources:
        groups = {}
        with gzip.open(archive, "rt") as rows:
            for line in rows:
                r = json.loads(line)
                if r["build"] == ("2386" if source == "local" else "2.0.0.5.2340"):
                    groups.setdefault(r["battle"], set()).add(r["round"])
        aliases = {key: f"{source}-{i:04}" for i, key in enumerate(sorted(groups))}
        seen = set()
        battles = set()
        with path.open() as rows:
            for line in rows:
                r = json.loads(line)
                validate(r)
                index = r["index"]
                if index in seen or r["round"] not in groups.get(r["battle"], ()):
                    raise ValueError(
                        f"{source} duplicate index or unknown source round at {index}"
                    )
                seen.add(index)
                alias = aliases[r["battle"]]
                battles.add(alias)
                x = r["features"]
                first = next((v for v in x if v), 0)
                if not first:
                    counts["zero_vector"] += 1
                    continue
                sign = 1 if first > 0 else -1
                key = hashlib.sha256(
                    struct.pack("<91d", *(sign * v if v else 0 for v in x))
                ).digest()
                # Whitelist fields. Never serialize input identifiers or free text.
                item = (
                    alias,
                    r["round"],
                    index,
                    sign * r["winner"],
                    x,
                    r["damage"],
                    r["winner"],
                )
                old = examples.get(key)
                if old is not None:
                    if old[3] != item[3]:
                        conflicts.add(key)
                    if old[:3] < item[:3]:
                        continue
                examples[key] = item
        sources_report[source] = dict(
            rows=len(seen), battles=len(battles), sha256=digest(path)
        )

    kept = Counter()
    with tempfile.TemporaryDirectory(dir=output.parent) as temp:
        dest = Path(temp) / output.name
        with (
            dest.open("wb") as stream,
            gzip.GzipFile(
                filename="", fileobj=stream, mode="wb", mtime=0, compresslevel=6
            ) as out,
        ):
            for key, (alias, rnd, _, _, x, damage, winner) in sorted(examples.items()):
                if key in conflicts:
                    continue
                row = dict(
                    schema=1,
                    build="2386",
                    battle=alias,
                    round=rnd,
                    index=counts["kept"],
                    features=x,
                    damage=damage,
                    winner=winner,
                )
                out.write(
                    (
                        json.dumps(row, separators=(",", ":"), allow_nan=False) + "\n"
                    ).encode()
                )
                kept[alias] += 1
                counts["kept"] += 1
        if not kept:
            raise ValueError("No usable examples")
        dest.replace(output)
    for name, info in sources_report.items():
        subset = [n for alias, n in kept.items() if alias.startswith(name + "-")]
        info.update(kept_rows=sum(subset), kept_battles=len(subset))
    total = sum(v["rows"] for v in sources_report.values())
    return dict(
        sources=sources_report,
        rows=counts["kept"],
        battles=len(kept),
        zero_vectors=counts["zero_vector"],
        conflicting_vectors=len(conflicts),
        repeated_vectors=total - counts["zero_vector"] - len(examples),
        sha256=digest(output),
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--local", required=True, type=Path)
    parser.add_argument("--tournament", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    report = consolidate(
        [
            ("local", args.local, CORPUS / "local.jsonl.gz"),
            ("tournament", args.tournament, CORPUS / "tournaments-2340.jsonl.gz"),
        ],
        args.out,
    )
    args.out.with_suffix(".manifest.json").write_text(
        json.dumps(report, indent=2) + "\n"
    )
    print(report)
