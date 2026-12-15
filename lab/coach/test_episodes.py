import collections
import copy
import unittest

from lab.coach import episodes
from lab.coach import pipeline


class Episodes(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.battles, _ = pipeline.load_2386_battles(pipeline.DEFAULT_CORPUS)

    def test_paired_examples_and_split(self):
        counts = collections.Counter()
        rows = list(episodes.episodes(self.battles, counts))
        self.assertGreater(counts["verified_pairs"], 0)
        self.assertEqual(len(rows), counts["verified_pairs"] * 2)
        assigned = {}
        for own, enemy in zip(rows[::2], rows[1::2]):
            self.assertEqual(own["targets"]["policy"], enemy["targets"]["opponent"])
            self.assertEqual(own["observation"]["own"], enemy["observation"]["opponent"])
            self.assertEqual(assigned.setdefault(own["episode"], own["split"]), enemy["split"])
            self.assertFalse(own["transition"]["economy_verified"])

    def test_mismatch_and_no_future_features(self):
        battle = copy.deepcopy(next(b for b in self.battles
                                    if list(episodes.episodes([b[:2]], collections.Counter())))[:2])
        def read():
            return list(episodes.episodes([battle], collections.Counter()))
        first = read()[0]
        player = battle[1]["snapshot"]["players"]["0"]
        player["units"].clear()
        player["actions"] = [{"kind": "buy", "undone": True},
                             {"kind": "reinforcement"}, {"kind": "finish"}]
        changed = read()[0]
        self.assertEqual(changed["observation"], first["observation"])
        self.assertTrue(changed["targets"]["policy"]["no_purchase"])
        player["reactor_hp"] += 1
        self.assertEqual(read(), [])
