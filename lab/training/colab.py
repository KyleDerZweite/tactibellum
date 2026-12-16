"""Train a frozen Mechcore dataset on a disposable Colab CPU runtime."""
import argparse
import gzip
import json
from pathlib import Path
import secrets
import subprocess
import tempfile

from lab.training.mechcore import load_dataset, split_by_battle


def rows(source, remaining):
    # Freeze the file size before reading a running generator's append-only log.
    with source.open("rb") as src:
        while remaining:
            line = src.readline(min(remaining, 65536))
            if not line.endswith(b"\n"):
                raise ValueError("Incomplete or oversized row. Retry after the next flush.")
            remaining -= len(line)
            row = json.loads(line)
            key = row["battle"]
            if not isinstance(key, str) or not key.strip():
                raise ValueError("Missing battle group")
            yield row


def prepare(source: Path, dest: Path):
    size = source.stat().st_size
    # Preserve the trainer's sorted battle order for identical local and cloud splits.
    keys = sorted({row["battle"] for row in rows(source, size)})
    groups = {key: f"{i:012d}" for i, key in enumerate(keys)}
    with gzip.open(dest, "wt", encoding="utf-8") as out:
        for row in rows(source, size):
            # Send numeric labels and features only. Group IDs are local to this export.
            record = {k: row[k] for k in ("schema", "build", "index", "round", "features", "damage", "winner")}
            record["battle"] = groups[row["battle"]]
            out.write(json.dumps(record, allow_nan=False) + "\n")
    data = load_dataset(dest)
    split_by_battle(data.battles, seed=42)
    print(f"Prepared {len(data.battles)} rows from {len(groups)} battles", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--run", action="store_true", help="Allocate a CPU session and train")
    args = parser.parse_args()
    session = "tb-" + secrets.token_hex(6)

    def cli(command, *params, timeout=180):
        subprocess.run(["colab", command, "-s", session, *params], check=True, timeout=timeout)

    with tempfile.TemporaryDirectory() as tmp:
        dataset = Path(tmp) / "boards.jsonl.gz"
        prepare(args.input, dataset)
        if not args.run:
            return
        args.out.parent.mkdir(parents=True, exist_ok=True)
        if args.out.exists():
            raise FileExistsError(args.out)
        print(f"Starting CPU session {session}", flush=True)
        try:
            cli("new")
            cli("upload", Path(__file__).with_name("mechcore.py"), "mechcore.py")
            cli("upload", dataset, "boards.jsonl.gz")
            runner = Path(tmp) / "train.py"
            runner.write_text(
                "import subprocess, sys\n"
                "subprocess.run([sys.executable, 'mechcore.py', '--input', 'boards.jsonl.gz', "
                "'--out', 'model.json', '--max-seconds', '600'], check=True, timeout=780)\n"
            )
            cli("exec", "--timeout", "840", "-f", runner, timeout=900)
            with tempfile.TemporaryDirectory(dir=args.out.parent) as stage:
                result = Path(stage) / "model.json"
                cli("download", "model.json", result)
                artifact = json.loads(result.read_text())
                if artifact.get("research_only") is not True or not artifact.get("metrics"):
                    raise ValueError("Unexpected model artifact")
                args.out.hardlink_to(result)
        finally:
            cli("stop", timeout=90)


if __name__ == "__main__":
    main()
