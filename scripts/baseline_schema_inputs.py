"""Read the inputs of the fixed 9.3.5 schema recording."""

from pathlib import Path
import re
import subprocess


CUT_REF = "a8e8057afdb67ac6bac9bc823ac2ced3f563a9b8"
ROOT = Path(__file__).resolve().parent.parent


def read_inputs(fixture):
    recorded = (Path(fixture) / "ref.txt").read_text().strip()
    if recorded != CUT_REF:
        raise ValueError(f"cut_ref {recorded!r} does not match {CUT_REF}")
    source = subprocess.check_output(
        [
            "git", "show",
            f"{CUT_REF}:crates/jojobot-adapters/src/dolt/migrate.rs",
        ],
        cwd=ROOT,
        text=True,
    )
    versions = re.findall(r'^\s+version: "([^"]+)",$', source, re.MULTILINE)
    if (
        len(versions) != 146
        or len(set(versions)) != 146
        or versions[-1] != "0131_event_log_batch_checksum"
    ):
        raise ValueError("covered_versions do not describe the deployed cut")
    return {"cut_ref": recorded, "covered_versions": versions}
