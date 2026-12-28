#!/usr/bin/env python3
"""Judge a report of `cargo verus` (`--output-json --time-expanded`) for
scripts/ci/verus.sh.

    verus_report.py --max-seconds S REPORT
        Every function of the crate is proved, and none took longer than
        S seconds. Prints the slowest, in the job's summary too.
    verus_report.py --must-fail FUNCTION [--must-fail FUNCTION...] REPORT
        The proof of each FUNCTION fails, and no other: for a planted
        defect.
        Code that does not compile gives no such report, so it does not
        count as a failed proof.

Exit 0 when that holds, 1 when it does not, 2 when there is no report.
"""

import argparse
import json
import os
import sys


def parse(text):
    """The report in what the run printed, or None."""
    found = None
    at = 0 if text.startswith("{\n") else text.find("\n{\n")
    while at != -1:
        try:
            value, _ = json.JSONDecoder().raw_decode(text[at:].lstrip("\n"))
        except json.JSONDecodeError:
            value = None
        if isinstance(value, dict) and "verification-results" in value:
            found = value
        at = text.find("\n{\n", at + 1)
    return found


def functions(report):
    """(seconds, name, proved) of each function, the slowest first."""
    modules = report["times-ms"]["smt"]["smt-run-module-times"]
    return sorted(
        (
            (f["time-micros"] / 1e6, f["function"], f["success"])
            for module in modules
            for f in module.get("function-breakdown", [])
        ),
        reverse=True,
    )


def judge(report, max_seconds=None, must_fail=None):
    """What is wrong with the report, as a list of lines."""
    results = report["verification-results"]
    times = functions(report)
    failed = sorted({name for _, name, proved in times if not proved})
    wrong = []
    if not results.get("is-verifying-entire-crate"):
        wrong.append("the run did not cover the whole crate")
    if results.get("encountered-vir-error"):
        wrong.append("the verifier refused the code before it proved anything")
    if not results.get("verified"):
        wrong.append("no function was proved")
    if must_fail is not None:
        if failed != sorted(must_fail) or not results.get("errors"):
            wrong.append(f"the proof of {' and '.join(must_fail)} alone must fail; failed: {failed}")
        return wrong
    if failed or results.get("errors") or not results.get("success"):
        wrong.append(f"not proved: {failed or 'see the errors above'}")
    if not times:
        wrong.append("the report has no time of any function")
    for seconds, name, _ in times:
        if seconds > max_seconds:
            wrong.append(f"{name} took {seconds:.1f} s, over {max_seconds:g} s")
    return wrong


def main():
    parser = argparse.ArgumentParser()
    what = parser.add_mutually_exclusive_group(required=True)
    what.add_argument("--max-seconds", type=float)
    what.add_argument("--must-fail", action="append")
    parser.add_argument("report")
    args = parser.parse_args()
    with open(args.report, encoding="utf-8") as file:
        report = parse(file.read())
    if report is None:
        print("there is no report: the code did not compile, or the verifier did not run")
        return 2
    wrong = judge(report, args.max_seconds, args.must_fail)
    lines = []
    if args.must_fail is not None:
        if not wrong:
            lines += [f"the proof of {function} fails on it" for function in args.must_fail]
    else:
        results = report["verification-results"]
        total = report["times-ms"]["total"] / 1000
        lines.append(f"{results['verified']} verified, {results['errors']} errors, {total:.1f} s in all; the slowest:")
        lines += [f"- {name}: {seconds:.2f} s" for seconds, name, _ in functions(report)[:5]]
    lines += [f"WRONG: {line}" for line in wrong]
    print("\n".join(lines))
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a", encoding="utf-8") as file:
            file.write("\n".join(lines) + "\n\n")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
