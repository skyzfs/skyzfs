#!/usr/bin/env python3
"""Hold crates/skyzfs-proved/TRUSTED.md against the crate's source
(FIP-0001 §4.4, docs/fip-0001-verus.md).

    verus_trusted.py [CRATE]

Every line of the crate's src/ that takes something on trust, outside
comments and strings, must have its row in the section "Words in the
source" of TRUSTED.md, and every row its line. Such a line has

- a word of the families `assume`, `admit`, `axiom` or `external`; or
- an attribute that lets a function run for ever, which would prove
  anything of what comes after it (`exec_allows_no_decreases_clause`); or
- a `cfg`, but for `#[cfg(verus_keep_ghost)]`: the verifier sees the code
  under its own configuration alone, so a function that is compiled into
  the product under another one is not proved.

Exit 0 when they agree, 1 when they do not, 2 when the list cannot
be read.
"""

import collections
import pathlib
import re
import sys

HEADING = "## Words in the source"
WORD = re.compile(
    r"\b\w*(?:assume|admit|axiom|external|no_decreases|not_terminate)\w*|\bcfg(?:_\w+)?\b", re.IGNORECASE
)
# For the verifier alone, so no part of the product.
GHOST = "#[cfg(verus_keep_ghost)]"
# What is not code. A quote that begins no character literal is a
# lifetime's, and stays.
NOT_CODE = re.compile(
    r"""//[^\n]*
      | (?P<block>/\*)
      | \b(?:br|cr|r)(?P<hashes>\#*)".*?"(?P=hashes)
      | "(?:\\.|[^"\\])*"
      | '(?:\\[^\n]*?|[^'\\\n])'
    """,
    re.VERBOSE | re.DOTALL,
)
BLOCK = re.compile(r"/\*|\*/")


def code(text):
    """`text` with its comments and strings blanked, line by line."""
    out, at = [], 0
    while match := NOT_CODE.search(text, at):
        end = match.end()
        if match["block"]:
            depth = 1
            while depth and (edge := BLOCK.search(text, end)):
                depth += 1 if edge[0] == "/*" else -1
                end = edge.end()
            if depth:
                end = len(text)
        out += [text[at : match.start()], " ", re.sub(r"[^\n]", "", text[match.start() : end])]
        at = end
    return "".join(out) + text[at:]


def words(text):
    """The lines of code with such a word, each on one line. A line that
    begins with an attribute goes on to the line the attribute is on."""
    lines = [" ".join(line.split()) for line in code(text).splitlines()]
    found = []
    for i, line in enumerate(lines):
        if not WORD.search(line.replace(GHOST, "")):
            continue
        if line.startswith("#"):
            rest = (later for later in lines[i + 1 :] if later and not later.startswith("#"))
            line = f"{line} {next(rest, '')}".strip()
        found.append(line)
    return found


def listed(text):
    """The rows (file, line) of the list, or None without one."""
    _, heading, rest = text.partition(f"\n{HEADING}\n")
    if not heading:
        return None
    rows = re.findall(r"^\| `([^`]*)` \| `([^`]*)` \| *[^ |]", rest.split("\n## ")[0], re.MULTILINE)
    return [(file, line.replace(r"\|", "|")) for file, line in rows]


def main():
    default = pathlib.Path(__file__).resolve().parents[2] / "crates/skyzfs-proved"
    crate = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else default
    rows = listed((crate / "TRUSTED.md").read_text(encoding="utf-8"))
    sources = sorted((crate / "src").rglob("*.rs"))
    if rows is None or not sources:
        print(f"{crate}: no section '{HEADING}' in TRUSTED.md, or no source")
        return 2
    there = collections.Counter(
        (file.relative_to(crate).as_posix(), line)
        for file in sources
        for line in words(file.read_text(encoding="utf-8"))
    )
    named = collections.Counter(rows)
    for file, line in (there - named).elements():
        print(f"{file}: `{line}` is not in TRUSTED.md: name it there, and say why it may be believed")
    for file, line in (named - there).elements():
        print(f"TRUSTED.md: `{line}` is not in {file}: take the row out")
    if there != named:
        return 1
    print(f"TRUSTED.md names each of the {there.total()} places in the source")
    return 0


if __name__ == "__main__":
    sys.exit(main())
