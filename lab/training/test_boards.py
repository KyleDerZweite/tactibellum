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

    def test_v3_symmetry_geometry_and_padding(self):
        import torch
        from lab.training.v3 import Encoder, geometry, transform

        from lab.training.v3 import WIDTH

        u = torch.zeros(1, 3, WIDTH)
        u[0, :2, 0] = 1
        u[0, 1, 1] = 1
        u[0, 0, 2:5] = torch.tensor([3, -4, 6])
        u[0, 0, 6] = 1
        u[0, 1, 5] = 1
        edges = geometry(u)
        torch.testing.assert_close(edges[0, 0, 1, 6:9], torch.ones(3))
        self.assertAlmostEqual(edges[0, 0, 1, 4].item(), 5 / 300)
        for flip in (False, True):
            for swap in (False, True):
                v = transform(u, flip, swap)
                torch.testing.assert_close(transform(v, flip, swap), u)
                torch.testing.assert_close(
                    geometry(v)[:, :2, :2, 3:], edges[:, :2, :2, 3:]
                )
        net = Encoder(2).eval()
        with torch.no_grad():
            a, s = net(u)
            b, t = net(u[:, :2])
            torch.testing.assert_close(a, b, atol=1e-5, rtol=1e-5)
            torch.testing.assert_close(s[:, :2], t, atol=1e-5, rtol=1e-5)
            u[:, :, -1] = 1
            torch.testing.assert_close(net(u)[0], a)

    def test_spatial_effects_and_side_context(self):
        import torch
        from lab.training.v3 import WIDTH, SLOTS, geometry, transform, spatial

        u = torch.zeros(1, 2, WIDTH)
        u[0, :, 0] = 1
        u[0, 0, 23] = 17
        u[0, 1, 2] = 70
        u[0, 1, 21:23] = torch.tensor([2, 70])
        self.assertEqual(geometry(u)[0, 0, 1, -1], 1)
        self.assertEqual(geometry(u)[0, 1, 0, -1], 0)
        self.assertEqual(transform(u, False, True)[0, 0, 23 + SLOTS], 17)
        u[0, 1, 2] += 1
        self.assertEqual(geometry(u)[0, 0, 1, -1], 0)
        self.assertFalse(spatial(u, torch.zeros(1, 91)).any())

    def test_hybrid_augmentation_matches_transformed_coordinates(self):
        import torch
        from lab.training.v3 import augment_spatial, spatial, transform

        from lab.training.v3 import WIDTH

        u = torch.zeros(1, 2, WIDTH)
        u[0, :, 0] = 1
        u[0, 1, 1] = 1
        u[0, :, 2:4] = torch.tensor([[23.0, -110.0], [-30.0, 40.0]])
        f = torch.ones(1, 91)
        expected = torch.cat(
            [
                spatial(transform(u, a, b), -f if b else f)
                for b in (False, True)
                for a in (False, True)
            ]
        )
        torch.testing.assert_close(augment_spatial(spatial(u, f)), expected)

    @unittest.skipUnless(
        importlib.util.find_spec("duckdb") and importlib.util.find_spec("sklearn"),
        "optional CV dependencies",
    )
    def test_cv_excludes_held_variants_and_scores_joint_wins(self):
        from lab.training.cv import folds, wins

        groups = list("aabbccddeeffgg")
        parents = list("abcdefgxyz")
        tested = []
        used = set()
        for train, test, pre in folds(groups, parents):
            held = {groups[i] for i in test}
            self.assertTrue(held.isdisjoint(groups[i] for i in train))
            self.assertTrue(held.isdisjoint(parents[i - len(groups)] for i in pre))
            tested.extend(test)
            used.update(pre)
        self.assertEqual(sorted(tested), list(range(len(groups))))
        self.assertEqual(len(used), len(parents))
        base = dict(accuracy=0.6, brier=0.23, hp_mae=600)
        self.assertFalse(wins(dict(accuracy=0.7, brier=0.21, hp_mae=600), base))
        self.assertTrue(wins(dict(accuracy=0.7, brier=0.21, hp_mae=599), base))

    @unittest.skipUnless(
        importlib.util.find_spec("duckdb") and importlib.util.find_spec("sklearn"),
        "optional CV dependencies",
    )
    def test_pure_folds_keep_parent_matches_apart(self):
        from lab.training.cv import pure_folds

        parents = [str(i // 4) for i in range(120)]
        tested = []
        for train, test in pure_folds(parents):
            self.assertFalse({parents[i] for i in train} & {parents[i] for i in test})
            tested.extend(test)
        self.assertEqual(sorted(tested), list(range(len(parents))))

    def test_float_geometry_bias_matches_evaluation_with_gradients(self):
        import torch
        from lab.training.v3 import Encoder

        torch.manual_seed(42)
        model = Encoder(5, 64, 0.25).eval()
        from lab.training.v3 import WIDTH

        x = torch.rand(4, 8, WIDTH)
        x[:, :, 0] = 2
        x[:, :, 1] = torch.arange(8) % 2
        x[:, :, 2:4] *= 100
        expected = model(x)[0].detach()
        with torch.no_grad():
            torch.testing.assert_close(model(x)[0], expected, atol=1e-5, rtol=1e-5)
