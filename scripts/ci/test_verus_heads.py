#!/usr/bin/env python3
"""Tests of the checks that verus.sh makes of a planted patch's head: a
patch may ask for no test only where it touches one model file, and for
no proof only where it touches the file that has none."""

import pathlib
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
CUTS = "crates/skyzfs-proved/src/cuts"
MODEL = f"{CUTS}/model.rs"
STATEMENT = "crates/skyzfs-proved/src/state/spec.rs"
RECORDS = "crates/skyzfs-proved/src/state/records.rs"
FORMAT = "crates/skyzfs-proved/src/intent/format.rs"


def heads(proof, test, path):
    """The exit status of `verus.sh heads` for a patch with this head
    that changes `path`."""
    patch = (
        f"Proof: {proof}\nPackage: skyzfs-proved\nTest: {test}\n\n"
        f"--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-a\n+b\n"
    )
    with tempfile.NamedTemporaryFile("w", suffix=".patch") as file:
        file.write(patch)
        file.flush()
        done = subprocess.run(
            ["bash", str(ROOT / "scripts/ci/verus.sh"), "heads", file.name],
            capture_output=True,
            check=False,
        )
    return done.returncode


class Heads(unittest.TestCase):
    def test_a_model_may_ask_for_no_test(self):
        self.assertEqual(heads("f", "none", MODEL), 0)

    def test_a_statement_may_ask_for_no_test(self):
        self.assertEqual(heads("f", "none", STATEMENT), 0)

    def test_code_may_not_ask_for_no_test(self):
        self.assertEqual(heads("f", "none", FORMAT), 2)
        self.assertEqual(heads("f", "none", RECORDS), 2)

    def test_a_padded_none_is_refused(self):
        for test in (" none", "none ", "\tnone"):
            with self.subTest(test=test):
                self.assertEqual(heads("none", test, FORMAT), 2)
                self.assertEqual(heads("f", test, FORMAT), 2)

    def test_a_patch_of_the_format_may_ask_for_no_proof_but_not_neither(self):
        self.assertEqual(heads("none", "a::test", FORMAT), 0)
        self.assertEqual(heads("none", "none", FORMAT), 2)

    def test_a_patch_may_name_more_than_one_proof_but_not_none_among_them(self):
        self.assertEqual(heads("f\nProof: g", "none", MODEL), 0)
        self.assertEqual(heads("f\nProof: none", "a::test", FORMAT), 2)
        self.assertEqual(heads("none\nProof: f", "a::test", FORMAT), 2)


if __name__ == "__main__":
    unittest.main()
