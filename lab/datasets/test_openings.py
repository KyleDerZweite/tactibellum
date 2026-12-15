import unittest

from lab.coach.pipeline import DEFAULT_CORPUS
from lab.datasets.openings import select


class Openings(unittest.TestCase):
    def test_battle_split_and_hidden_fields(self):
        rows = list(select(DEFAULT_CORPUS, 2, 1))
        self.assertEqual([r["split"] for r in rows], ["train", "train", "test", "test"])
        self.assertEqual(len({r["episode"] for r in rows}), 4)
        for row in rows:
            self.assertNotIn("battle", row)
            self.assertIsNone(row["snapshot"]["outcome"])
            self.assertTrue(all(not p["actions"] for p in row["snapshot"]["players"].values()))

    def test_empty_request_is_rejected(self):
        with self.assertRaises(ValueError):
            list(select(DEFAULT_CORPUS, 0, 1))
