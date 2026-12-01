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
        # The producer records the commit peeled from the annotated deploy tag.
        (self.fixture / "ref.txt").write_text(
            "90682d5b570b87cb868526c2ec24ff9acfde0a52\n"
        )

    def test_reads_the_recorded_ref(self):
        self.assertEqual(
            read_inputs(self.fixture)["cut_ref"],
            "a8e8057afdb67ac6bac9bc823ac2ced3f563a9b8",
        )
        self.assertEqual(
            read_inputs(self.fixture)["cut_commit"],
            "90682d5b570b87cb868526c2ec24ff9acfde0a52",
        )

    def test_refuses_the_unpeeled_tag_as_a_recorded_commit(self):
        (self.fixture / "ref.txt").write_text(
            "a8e8057afdb67ac6bac9bc823ac2ced3f563a9b8\n"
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

    def test_covers_the_exact_deployed_ladder(self):
        versions = read_inputs(self.fixture)["covered_versions"]
        self.assertEqual(len(versions), 146)
        self.assertEqual(len(set(versions)), 146)
        self.assertEqual(versions[0], "0001_session")
        self.assertEqual(versions[-1], "0131_event_log_batch_checksum")


if __name__ == "__main__":
    unittest.main()
