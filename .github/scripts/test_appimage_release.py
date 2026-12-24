import unittest

from appimage_release import latest_nightly, next_nightly


class Versions(unittest.TestCase):
    def test_nightly_previews_the_next_unreleased_version(self):
        self.assertEqual(next_nightly("0.1.5", ["v0.1.4", "v0.1.5"], "20261224", "7"),
                         "0.1.6-nightly.20261224.7")
        self.assertEqual(next_nightly("0.2.0", ["v0.1.5"], "20261224", "7"),
                         "0.2.0-nightly.20261224.7")
        self.assertEqual(next_nightly("0.1.5", ["nightly", "v0.1.10", "v0.1.9"], "20261224", "7"),
                         "0.1.11-nightly.20261224.7")

    def test_latest_nightly_compares_numbers(self):
        tags = ["v0.1.5", "nightly", "v0.1.6-nightly.20261224.9", "v0.1.6-nightly.20261224.10"]
        self.assertEqual(latest_nightly(tags), "v0.1.6-nightly.20261224.10")
        with self.assertRaises(ValueError):
            latest_nightly(["v0.1.5"])


if __name__ == "__main__":
    unittest.main()
