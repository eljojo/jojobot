"""Read the inputs of the fixed 9.3.6 schema recording."""

from pathlib import Path
import re
import subprocess


CUT_REF = "0eff09ad66324cc5002be771afcf5bee7f478da3"
ROOT = Path(__file__).resolve().parent.parent


def read_inputs(fixture):
    recorded = (Path(fixture) / "ref.txt").read_text().strip()
    # The immutable ref can name an annotated tag; the producer records its commit.
    commit = subprocess.check_output(
        ["git", "rev-parse", f"{CUT_REF}^{{commit}}"], cwd=ROOT, text=True
    ).strip()
    if recorded != commit:
        raise ValueError(
            f"cut_commit {recorded!r} does not match {commit} for cut_ref {CUT_REF}"
        )
    source = subprocess.check_output(
        [
            "git", "show",
            f"{commit}:crates/jojobot-adapters/src/dolt/migrate.rs",
        ],
        cwd=ROOT,
        text=True,
    )
    versions = re.findall(r'^\s+version: "([^"]+)",$', source, re.MULTILINE)
    if versions != ["0132_kind_leaves", "baseline-1"]:
        raise ValueError("covered_versions do not describe the deployed cut")
    return {"cut_ref": CUT_REF, "cut_commit": commit, "covered_versions": versions}
