#!/usr/bin/env python3
"""Tests of how verus.sh divides the planted patches among the jobs of
ci.yml: each patch is in one part, and a part that does not exist is an
error and never a run of nothing."""

import pathlib
import re
import subprocess
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
PATCHES = sorted(
    path.name for path in (ROOT / "crates/skyzfs-proved/defects").glob("*.patch")
)
WORKFLOW = ROOT / ".github/workflows/ci.yml"


def verus(*arguments):
    return subprocess.run(
        ["bash", str(ROOT / "scripts/ci/verus.sh"), *arguments],
        capture_output=True,
        text=True,
        check=False,
    )


def patches(*arguments):
    """The names that `verus.sh patches` prints, which are those that
    `verus.sh defects` takes for the same arguments."""
    done = verus("patches", *arguments)
    if done.returncode != 0:
        raise AssertionError(f"{arguments}: {done.stderr}")
    return done.stdout.splitlines()


def parts_in_ci():
    """The parts that the matrix of `proved-defects-shard` names."""
    text = WORKFLOW.read_text(encoding="utf-8")
    job = re.search(r"^  proved-defects-shard:\n((?:    .*\n|\n)+)", text, re.M)
    listed = re.search(r"^        shard: \[(.*)\]$", job[1], re.M)
    return [part.strip().strip('"') for part in listed[1].split(",")]


class Shards(unittest.TestCase):
    def test_with_no_part_asked_it_is_every_patch(self):
        self.assertTrue(PATCHES)
        self.assertEqual(patches(), PATCHES)

    def test_the_parts_hold_each_patch_once_and_are_of_one_size(self):
        for of in (1, 2, 3, 4, 5, 7, len(PATCHES)):
            with self.subTest(of=of):
                parts = [patches("--shard", f"{part}/{of}") for part in range(1, of + 1)]
                self.assertEqual(sorted(sum(parts, [])), PATCHES)
                sizes = [len(part) for part in parts]
                self.assertLessEqual(max(sizes) - min(sizes), 1)

    def test_the_jobs_of_ci_hold_each_patch_once(self):
        parts = parts_in_ci()
        self.assertEqual(parts, [f"{n}/{len(parts)}" for n in range(1, len(parts) + 1)])
        held = [patch for part in parts for patch in patches("--shard", part)]
        self.assertEqual(sorted(held), PATCHES)

    def test_a_part_that_is_not_one_is_an_error(self):
        over = len(PATCHES) + 1
        for part in (
            "", "1", "/", "1/", "/4", "0/4", "5/4", "-1/4", "01/4", "1/04", "1/0",
            "a/b", "1/4/2", "1/4 ", " 1/4", "1.0/4", "1/4\n2/4", f"{over}/{over}",
        ):
            # `defects` too: it must stop before it gets the verifier.
            for command in ("patches", "defects"):
                with self.subTest(part=part, command=command):
                    done = verus(command, "--shard", part)
                    self.assertEqual(done.returncode, 2, done.stderr)
                    self.assertEqual(done.stdout, "")

    def test_a_part_must_be_said_and_no_patch_beside_it(self):
        for arguments in (
            ["--shard"],
            ["--shard", "1/4", PATCHES[0]],
            ["--shard", "1/4", "--shard", "2/4"],
            [PATCHES[0], "--shard", "1/4"],
        ):
            for command in ("patches", "defects"):
                with self.subTest(arguments=arguments, command=command):
                    done = verus(command, *arguments)
                    self.assertEqual(done.returncode, 2)
                    # One line, from the check of the arguments: nothing
                    # was fetched or run before it.
                    self.assertEqual(done.stdout, "")
                    self.assertEqual(len(done.stderr.splitlines()), 1, done.stderr)
                    self.assertRegex(done.stderr, "--shard|not a part")


if __name__ == "__main__":
    unittest.main()
