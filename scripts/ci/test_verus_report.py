#!/usr/bin/env python3
"""Tests of verus_report.py on made-up reports: what counts as proved, as
too slow, and as a planted defect refused."""

import json
import unittest

import verus_report


def report(functions, **results):
    """A report as `cargo verus` prints it, for (name, seconds, proved)."""
    failed = sum(1 for _, _, proved in functions if not proved)
    return {
        "verification-results": {
            "encountered-vir-error": False,
            "success": failed == 0,
            "verified": len(functions) - failed,
            "errors": failed,
            "is-verifying-entire-crate": True,
            **results,
        },
        "times-ms": {
            "total": 1,
            "smt": {
                "smt-run-module-times": [
                    {"module": "empty"},
                    {
                        "module": "m",
                        "function-breakdown": [
                            {"function": name, "time-micros": seconds * 1e6, "success": proved}
                            for name, seconds, proved in functions
                        ],
                    },
                ]
            },
        },
    }


class Judge(unittest.TestCase):
    def test_all_proved_in_time(self):
        self.assertEqual(verus_report.judge(report([("a", 1, True), ("b", 9.9, True)]), 10), [])

    def test_a_failed_proof(self):
        self.assertTrue(verus_report.judge(report([("a", 1, True), ("b", 1, False)]), 10))
        self.assertTrue(verus_report.judge(report([("a", 1, True)], errors=1), 10))
        self.assertTrue(verus_report.judge(report([("a", 1, True)], success=False), 10))

    def test_a_slow_function(self):
        wrong = verus_report.judge(report([("a", 1, True), ("b", 10.1, True)]), 10)
        self.assertEqual(wrong, ["b took 10.1 s, over 10 s"])

    def test_a_report_without_times_does_not_keep_the_limit(self):
        timed = report([("a", 11, True)])
        self.assertEqual(verus_report.judge(timed, 10), ["a took 11.0 s, over 10 s"])
        for module in timed["times-ms"]["smt"]["smt-run-module-times"]:
            module.pop("function-breakdown", None)
        self.assertEqual(verus_report.judge(timed, 10), ["the report has no time of any function"])

    def test_nothing_proved_or_not_all_of_the_crate(self):
        self.assertTrue(verus_report.judge(report([]), 10))
        self.assertTrue(verus_report.judge(report([("a", 1, True)], **{"is-verifying-entire-crate": False}), 10))
        self.assertTrue(verus_report.judge(report([("a", 1, True)], **{"encountered-vir-error": True}), 10))

    def test_a_defect_fails_its_own_proof_and_no_other(self):
        self.assertEqual(verus_report.judge(report([("a", 1, False), ("b", 1, True)]), must_fail=["a"]), [])
        for functions in [
            [("a", 1, True), ("b", 1, True)],
            [("a", 1, True), ("b", 1, False)],
            [("a", 1, False), ("b", 1, False), ("c", 1, True)],
        ]:
            self.assertTrue(verus_report.judge(report(functions), must_fail=["a"]))
        code_refused = report([("a", 1, False), ("b", 1, True)], **{"encountered-vir-error": True})
        self.assertTrue(verus_report.judge(code_refused, must_fail=["a"]))

    def test_a_defect_that_names_two_proofs_fails_both_and_no_other(self):
        both = report([("b", 1, False), ("a", 1, False), ("c", 1, True)])
        self.assertEqual(verus_report.judge(both, must_fail=["a", "b"]), [])
        for functions in [
            [("a", 1, False), ("b", 1, True), ("c", 1, True)],
            [("a", 1, False), ("b", 1, False), ("c", 1, False), ("d", 1, True)],
        ]:
            self.assertTrue(verus_report.judge(report(functions), must_fail=["a", "b"]))


class Parse(unittest.TestCase):
    def test_the_report_is_found_among_other_lines(self):
        text = json.dumps(report([("a", 1, True)]), indent=2)
        for before in ["", "a line\n", '{\n  "another": 1\n}\n', "{\nno json\n"]:
            self.assertEqual(verus_report.parse(f"{before}{text}\n")["times-ms"]["total"], 1)

    def test_a_run_without_a_report(self):
        for text in ["", "error: could not compile\n", '{\n  "another": 1\n}\n']:
            self.assertIsNone(verus_report.parse(text))


if __name__ == "__main__":
    unittest.main()
