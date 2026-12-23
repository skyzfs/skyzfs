#!/usr/bin/env python3
"""Tests of verus_trusted.py: which lines of the source count, and that
the list and the source must agree in both directions."""

import pathlib
import subprocess
import sys
import tempfile
import unittest

import verus_trusted as trusted

LIST = """# What the proofs assume

A row outside the section: | `src/lib.rs` | `admit();` | no |

## Words in the source

| File | Line | Why |
|---|---|---|
"""


class Words(unittest.TestCase):
    def test_each_family_counts(self):
        for line in [
            "assume(x > 0);",
            "proof { admit(); }",
            "axiom fn two() ensures 1 + 1 == 2;",
            "broadcast use axiom_seq_len;",
            "pub assume_specification[ u64::pow ](x: u64, n: u32) -> u64;",
            "Tracked::assume_new()",
        ]:
            self.assertEqual(trusted.words(f"fn a() {{}}\n    {line}\n"), [line])

    def test_code_that_the_verifier_does_not_see_or_not_to_its_end_counts(self):
        for attribute in [
            "#[cfg(not(verus_keep_ghost))]",
            "#[cfg( not( verus_keep_ghost ) )]",
            "#[cfg(feature = )]",
            "#[cfg(any(verus_keep_ghost, unix))]",
            "#[cfg_attr(not(verus_keep_ghost), inline)]",
            "#[verifier::exec_allows_no_decreases_clause]",
            "#[verifier(exec_allows_no_decreases_clause)]",
            "#[verifier::may_not_terminate]",
        ]:
            source = f"{attribute}\npub fn spin() {{\n    loop {{}}\n}}\n"
            self.assertEqual(trusted.words(source), [f"{attribute} pub fn spin() {{"])
        self.assertEqual(trusted.words("if cfg!(not(verus_keep_ghost)) {\n}\n"), ["if cfg!(not(verus_keep_ghost)) {"])
        self.assertEqual(trusted.words("#[cfg(\n    not(verus_keep_ghost)\n)]\nfn a() {}\n"), ["#[cfg( not(verus_keep_ghost)"])

    def test_what_only_the_verifier_sees_does_not_count(self):
        source = "#[cfg(verus_keep_ghost)]\nuse super::spec::*;\n"
        self.assertEqual(trusted.words(source), [])
        both = "#[cfg(verus_keep_ghost)] #[cfg(not(verus_keep_ghost))] fn a() {}\n"
        self.assertEqual(len(trusted.words(both)), 1)

    def test_an_attribute_is_named_with_what_it_is_on(self):
        for attribute in [
            "#[verifier::external]",
            "#[verifier::external_body]",
            "#[verifier(external_body)]",
            "#[verifier::external_fn_specification]",
            "#[verifier::external_type_specification]",
            "#[verifier::external_trait_specification]",
            "#[cfg_attr(verus_keep_ghost, verifier::external_body)]",
        ]:
            source = f"{attribute}\n#[inline]\n\npub  fn trust(x: u64) -> u64 {{\n    x\n}}\n"
            self.assertEqual(trusted.words(source), [f"{attribute} pub fn trust(x: u64) -> u64 {{"])

    def test_comments_and_strings_do_not_count(self):
        source = """//! We assume nothing.
/* admit(); /* external */ axiom */
let s = "assume(false)"; let r = r#"an "external" one"#; let q = '"';
let t = "a \\" admit()"; // axiom
fn load<'a>(x: &'a u64) {}
"""
        self.assertEqual(trusted.words(source), [])

    def test_code_beside_comments_and_strings_counts(self):
        source = """fn a<'a>(x: &'a u64) { assume(false); /* why */ }
let q = '"'; admit(); let r = '"';
let c = '\\''; admit(); // no
"/*"; admit();
"""
        self.assertEqual(len(trusted.words(source)), 4)


class Agreement(unittest.TestCase):
    def run_on(self, source, rows, text=LIST):
        with tempfile.TemporaryDirectory() as path:
            crate = pathlib.Path(path)
            (crate / "src/deep").mkdir(parents=True)
            (crate / "src/lib.rs").write_text("pub mod deep;\n", encoding="utf-8")
            (crate / "src/deep/mod.rs").write_text(source, encoding="utf-8")
            table = "".join(f"| `{file}` | `{line}` | {why} |\n" for file, line, why in rows)
            (crate / "TRUSTED.md").write_text(text + table, encoding="utf-8")
            run = subprocess.run(
                [sys.executable, trusted.__file__, path], capture_output=True, text=True, check=False
            )
            return run.returncode, run.stdout

    def test_a_named_line_is_accepted(self):
        row = ("src/deep/mod.rs", "admit();", "a reason")
        self.assertEqual(self.run_on("fn a() {\n    admit();\n}\n", [row])[0], 0)
        self.assertEqual(self.run_on("fn a() {}\n", [])[0], 0)

    def test_a_line_that_is_not_named_fails(self):
        status, said = self.run_on("fn a() {\n    admit();\n}\n", [])
        self.assertEqual(status, 1)
        self.assertIn("src/deep/mod.rs: `admit();` is not in TRUSTED.md", said)

    def test_a_second_use_needs_a_second_row(self):
        row = ("src/deep/mod.rs", "admit();", "a reason")
        source = "fn a() {\n    admit();\n}\nfn b() {\n    admit();\n}\n"
        self.assertEqual(self.run_on(source, [row])[0], 1)
        self.assertEqual(self.run_on(source, [row, row])[0], 0)

    def test_a_row_for_another_file_or_without_a_reason_does_not_count(self):
        source = "fn a() {\n    admit();\n}\n"
        self.assertEqual(self.run_on(source, [("src/lib.rs", "admit();", "a reason")])[0], 1)
        self.assertEqual(self.run_on(source, [("src/deep/mod.rs", "admit();", "")])[0], 1)

    def test_a_row_whose_line_is_gone_fails(self):
        status, said = self.run_on("fn a() {}\n", [("src/deep/mod.rs", "admit();", "a reason")])
        self.assertEqual(status, 1)
        self.assertIn("take the row out", said)

    def test_a_list_that_cannot_be_read_is_an_error(self):
        self.assertEqual(self.run_on("fn a() {}\n", [], text="# Nothing\n")[0], 2)


if __name__ == "__main__":
    unittest.main()
