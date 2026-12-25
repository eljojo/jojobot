"""The recorder uses the deployed cut, never the newest checkout."""

from pathlib import Path
import tempfile
import unittest

from baseline_schema_inputs import read_inputs


class BaselineInputs(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.fixture = Path(self.directory.name)
        (self.fixture / "ref.txt").write_text(
            "0eff09ad66324cc5002be771afcf5bee7f478da3\n"
        )

    def test_reads_the_recorded_ref(self):
        self.assertEqual(
            read_inputs(self.fixture)["cut_ref"],
            "0eff09ad66324cc5002be771afcf5bee7f478da3",
        )
        self.assertEqual(
            read_inputs(self.fixture)["cut_commit"],
            "0eff09ad66324cc5002be771afcf5bee7f478da3",
        )

    def test_refuses_the_cut_before_this_one_as_a_recorded_commit(self):
        (self.fixture / "ref.txt").write_text(
            "90682d5b570b87cb868526c2ec24ff9acfde0a52\n"
        )
        with self.assertRaisesRegex(ValueError, "cut_commit"):
            read_inputs(self.fixture)

    def test_refuses_a_fixture_from_another_real_commit(self):
        import subprocess

        actual = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], text=True
        ).strip()
        (self.fixture / "ref.txt").write_text(actual + "\n")
        with self.assertRaisesRegex(ValueError, "cut_ref"):
            read_inputs(self.fixture)

    def test_covers_the_exact_deployed_ledger(self):
        self.assertEqual(
            read_inputs(self.fixture)["covered_versions"],
            ["0132_kind_leaves", "baseline-1"],
        )


if __name__ == "__main__":
    unittest.main()
