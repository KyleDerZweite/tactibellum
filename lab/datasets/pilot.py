"""Write a deterministic sample of anonymous rounds to stdout."""

import gzip
import json
import random
import sys


def main():
    rng = random.Random(42)
    rows = []
    for name, count in [("local", 200), ("tournaments-2340", 2600)]:
        with gzip.open(f"data/corpus/{name}.jsonl.gz") as stream:
            eligible = [
                line
                for line in stream
                if name != "local" or json.loads(line)["build"] == "2386"
            ]
        rows.extend(rng.sample(eligible, min(count, len(eligible))))
    rng.shuffle(rows)
    sys.stdout.buffer.writelines(rows)


if __name__ == "__main__":
    main()
