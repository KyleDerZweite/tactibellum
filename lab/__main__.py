"""Local research commands. Run from the repository root."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from lab.coach.pipeline import DEFAULT_CORPUS
from lab.datasets.openings import select


def generate(args):
    openings = list(select(args.corpus, args.per_split, args.round))
    with tempfile.TemporaryFile(dir=args.output.parent) as tmp:
        subprocess.run(
            [args.engine, "payoff-matrices"], check=True, stdout=tmp,
            input=b"".join(json.dumps(x).encode() + b"\n" for x in openings),
        )
        tmp.seek(0)
        from shutil import copyfileobj
        with args.output.open("xb") as output:
            copyfileobj(tmp, output)
    return {"matrices": len(openings), "round": args.round}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name, help_text in [
        ("evaluate", "Compare opponent and value models with held-out baselines"),
        ("verify", "Audit replay transitions for multi-round self-play"),
        ("matrices", "Simulate restricted simultaneous choices with Mechcore"),
    ]:
        cmd = commands.add_parser(name, help=help_text)
        cmd.add_argument("--corpus", type=Path, default=DEFAULT_CORPUS)
        if name == "matrices":
            cmd.add_argument("output", type=Path)
            cmd.add_argument("--engine", type=Path, default=Path("target/sim/tb-tools"))
            cmd.add_argument("--per-split", type=int, default=2)
            cmd.add_argument("--round", type=int, default=1)
    arena = commands.add_parser("arena", help="Train and test a masked single-round policy")
    arena.add_argument("input", type=Path)
    arena.add_argument("--seed", type=int, default=42)
    args = parser.parse_args()
    if args.command == "matrices":
        report = generate(args)
    elif args.command == "arena":
        from lab.selfplay.arena import run
        report = run(args.input, args.seed)
    elif args.command == "verify":
        from lab.evaluation.transitions import run
        report = run(args.corpus)
    else:
        from lab.training.opponent_value import run
        report = run(args.corpus)
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
