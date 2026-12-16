import importlib.util
import unittest


@unittest.skipUnless(importlib.util.find_spec("torch"), "optional PyTorch dependency")
class BoardTests(unittest.TestCase):
    def test_group_integrity(self):
        from lab.training.boards import split

        rows = [{"battle": str(i), "event": str(i // 4)} for i in range(80)] * 2
        train, val, test = split(rows)
        self.assertEqual(split(rows), [train, val, test])
        self.assertEqual(sorted(train + val + test), list(range(len(rows))))
        self.assertTrue(train and val and test)
        self.assertTrue(
            {rows[i]["battle"] for i in train}.isdisjoint(
                rows[i]["battle"] for i in val
            )
        )
        self.assertTrue(
            {rows[i]["event"] for i in test}.isdisjoint(
                rows[i]["event"] for i in train + val
            )
        )

    def test_side_swap_and_padding(self):
        import torch
        from lab.training.boards import BoardModel

        x = torch.randn(2, 96)
        t = torch.zeros(2, 2, 3, 6)
        t[:, :, 0, 0] = torch.tensor([2, 3])
        t[:, :, 0, 5] = 4
        with torch.no_grad():
            for kind in ("mlp", "spatial", "sets", "transformer"):
                model = BoardModel(kind, 5).eval()
                result = model(x, t)
                torch.testing.assert_close(result, -model(-x, t.flip(1)))
                torch.testing.assert_close(result, model(x, t.flip(2)))
                torch.testing.assert_close(result, model(x, t[:, :, :1]))
