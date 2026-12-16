import gzip
import json
from pathlib import Path
import tempfile
import unittest

from lab.datasets.synthetic import consolidate, validate


def sample(index, feature, winner):
    return dict(
        schema=1,
        build="2386",
        battle="private",
        round=1,
        name="private",
        index=index,
        features=[feature] + [0] * 90,
        damage=[max(0, -winner), max(0, winner)],
        winner=winner,
    )


class PublicationTests(unittest.TestCase):
    def test_quality_gate(self):
        for changes in (
            dict(features=[0]),
            dict(features=[float("nan")] * 91),
            dict(build="2340"),
            dict(damage=[-1, 0]),
            dict(winner=-1),
            dict(round=True),
        ):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                validate(sample(0, 1, 1) | changes)

    def test_mirrors_privacy_and_stability(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            archive, raw, output = root / "archive.gz", root / "raw", root / "output.gz"
            with gzip.open(archive, "wt") as rows:
                rows.write(json.dumps(dict(battle="private", build="2386", round=1)))
            records = [
                sample(0, 1, 1),
                sample(1, -1, -1),
                sample(2, 2, 1),
                sample(3, -2, 1),
                sample(4, 0, 0),
                sample(5, 3, 0),
            ]
            hashes = set()
            for order in (records, reversed(records)):
                raw.write_text("".join(json.dumps(r) + "\n" for r in order))
                report = consolidate([("local", raw, archive)], output)
                hashes.add(report["sha256"])
                self.assertEqual(report["rows"], 2)
                self.assertEqual(report["conflicting_vectors"], 1)
                self.assertEqual(report["zero_vectors"], 1)
                self.assertNotIn(b"private", gzip.decompress(output.read_bytes()))
            self.assertEqual(len(hashes), 1)
            for bad in (records[0], records[0] | dict(index=7, round=2)):
                raw.write_text(json.dumps(records[0]) + "\n" + json.dumps(bad))
                with self.assertRaises(ValueError):
                    consolidate([("local", raw, archive)], output)
