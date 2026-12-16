import gzip
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

from lab.training import colab
from lab.training.test_mechcore import _write_synthetic_jsonl


class ColabTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.source = self.root / "boards.jsonl"
        self.output = self.root / "result.json"
        _write_synthetic_jsonl(self.source)
        self.args = ["colab", "--input", str(self.source), "--out", str(self.output)]

    def test_private_export_preserves_split(self):
        dest = self.root / "export.gz"
        colab.prepare(self.source, dest)
        with gzip.open(dest, "rt") as src:
            self.assertNotIn("anon-battle", src.read())
        def split(path):
            data = colab.load_dataset(path)
            return {k: v.tolist() for k, v in colab.split_by_battle(data.battles, seed=42).items()}
        self.assertEqual(split(self.source), split(dest))

    def test_local_round_trip_and_cleanup(self):
        run = subprocess.run
        calls = []

        def fake(args, **kwargs):
            command = args[1]
            calls.append(command)
            if command == "upload":
                shutil.copy(args[-2], self.root / args[-1])
            elif command == "exec":
                run([sys.executable, args[-1]], cwd=self.root, capture_output=True, **kwargs)
            elif command == "download":
                shutil.copy(self.root / args[-2], args[-1])

        with patch.object(sys, "argv", self.args), patch.object(subprocess, "run", fake):
            colab.main()
            self.assertEqual(calls, [])
            self.args.append("--run")
            colab.main()
        self.assertEqual(calls, ["new", "upload", "upload", "exec", "download", "stop"])
        self.assertTrue(json.loads(self.output.read_text())["research_only"])

    def test_failure_stops_session(self):
        with patch.object(sys, "argv", self.args + ["--run"]), patch.object(
            subprocess, "run", side_effect=[None, OSError(), None]
        ) as run:
            with self.assertRaises(OSError):
                colab.main()
            self.assertEqual(run.call_args.args[0][1], "stop")
            self.assertFalse(self.output.exists())
