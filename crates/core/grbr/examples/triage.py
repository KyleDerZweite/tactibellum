"""Profile trusted local XML replays and select complementary fixtures. Keep stdout private."""

import argparse
import collections
import json
import pathlib
import re
import subprocess
import xml.etree.ElementTree as ET

Path = pathlib.Path


def fields(node, parent=""):
    path = parent + "/" + node.tag
    yield path, (node.text or "").strip()
    for name, value in node.attrib.items():
        yield path + "/@" + name, value
    for child in node:
        yield from fields(child, path)


def inspect(path):
    if path.stat().st_size > 8 * 1024 * 1024:
        raise ValueError("Replay exceeds 8 MiB")
    data = path.read_bytes()
    end = b"</BattleRecord>"
    start = data.index(b"<BattleRecord")
    root = ET.fromstring(data[start : data.index(end, start) + len(end)])
    mode = tuple(
        root.findtext("BattleInfo/" + k, "") for k in ("GameMode", "MatchMode")
    )
    return root.findtext("Version"), "/".join(mode), root


def export(path, dest):
    subprocess.run(["target/debug/examples/anonymize", path, dest], check=True)
    data = dest.read_bytes()
    data = re.sub(
        rb"<CreateTime>[^<]*</CreateTime>",
        b"<CreateTime>0001-01-01T00:00:00</CreateTime>",
        data,
    )
    dest.write_bytes(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--export", type=Path)
    parser.add_argument("--all-values", action="store_true")
    args = parser.parse_args()
    registry = {
        line.split("\t")[0]
        for line in Path("crates/core/grbr/src/fields.tsv").read_text().splitlines()
    }
    covered = {
        line.split("\t")[1]
        for line in Path("fixtures/grbr-fields.tsv").read_text().splitlines()
    }
    stats = collections.defaultdict(collections.Counter)
    files = collections.Counter()
    varying = collections.Counter()
    candidates = {}
    for file in sorted(args.directory.glob("*.grbr")):
        build, mode, root = inspect(file)
        local = collections.defaultdict(collections.Counter)
        for key, value in fields(root):
            local[key][value] += 1
        candidates[file] = (build, set(local) & registry)
        for key, counts in local.items():
            for group in ("all", build + "/" + mode):
                stats[key, group].update(counts)
                files[key, group] += 1
                varying[key, group] += int(len(counts) > 1)
    if not candidates:
        parser.error("No .grbr files found")
    for (key, group), counts in sorted(stats.items()):
        print(
            json.dumps(
                dict(
                    path=key,
                    group=group,
                    files=files[key, group],
                    varying=varying[key, group],
                    occurrences=sum(counts.values()),
                    distinct=len(counts),
                    values=counts.most_common(None if args.all_values else 10),
                )
            )
        )
    if args.export:
        args.export.mkdir(exist_ok=False)
        while candidates:
            file = max(candidates, key=lambda f: len(candidates[f][1] - covered))
            build, paths = candidates.pop(file)
            if paths <= covered:
                break
            export(file, args.export / f"coverage-{build}-{len(covered)}.grbr")
            covered.update(paths)


if __name__ == "__main__":
    main()
