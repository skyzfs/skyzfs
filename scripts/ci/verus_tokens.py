#!/usr/bin/env python3
"""Hold the list of who can hand out a `SyncToken`, an `IntentMap` or a
`CutState` of crates/skyzfs-proved, or a cut state's region, against the
crate's source (FIP-0001 §4.2, the defect T17 of
docs/fip-0001-phase1-defects.md; and rule C9 of
docs/fip-0001-stage2-model.md §3.3).

    verus_tokens.py [CRATE]

A token stands for one sync that has begun, a map for one that `intent`
made, and a cut state for a region that `state` began or checked and that
nothing else stores into. The compiler keeps the rest of the world from
making any of them, but not a new function inside the module: that one
verifies, and no test can name a function that is not there yet. So each
of these, in the crate's src/, must have its row in the section "What
hands out a token, a map or a cut state" of TRUSTED.md, and each row must
be there in the source:

- a function that is not private (`pub`, `pub(...)`, or in a trait or in
  the `impl` of one) and has one of the three types in its signature or
  in its body, whatever is around it, or takes `&mut self` of one: who
  has it by `&mut` can put another in its place. A function that has
  `dyn` in its signature or gives back an `impl` counts too: the type is
  hidden;
- a function that is not private, in an `impl` of a cut state, and can
  hand out its region: one that names a type of the `impl`'s `<...>`, or
  is generic itself, or takes an `impl` or a `fn`, and uses the field
  `region` or a function that names such a type;
- a constant, a static or a trait that has one, and is not private;
- the `impl` of a trait for one, or with one in its header;
- a field of one that is not private, and an attribute on one that is not
  in PLAIN: a `derive` of anything but `Debug`;
- what this script cannot see into: the definition of a macro, a macro
  that stands for items (but `verus!`), `include`, `#[path]`, an `extern`
  block, and an `impl`, a trait or a module inside a function.

One of the three types is meant by its name, by `Self` in an `impl` of it,
and by each name that stands for it: a type alias, a `use ... as`, a type
that has it in a field, and a function or constant that has it in its
signature or body, but for the functions of the three types themselves.

A function of the proofs (`spec`, `proof`) does not count, nor a `ghost`
or `tracked` type: none is in the product. Source that the script does
not know how to read is an error, not a pass.

What it does not notice: a change in the body of a function that is
listed (its contract and the proof speak for that); a function of `&self`
that changes a field of the type `Cell` or its like; and what a macro of
another crate, or its attribute on something else than the three types,
makes up out of nothing. `unsafe` could make any of them from its bytes,
so the crate must forbid it.

Exit 0 when they agree, 1 when they do not, 2 when the list or the source
cannot be read.
"""

import collections
import pathlib
import re
import sys

import verus_trusted

HEADING = "## What hands out a token, a map or a cut state"
# The type that has a region, and the field that it is in.
STATE, REGION = "CutState", "region"
TYPES = {"SyncToken", "IntentMap", STATE}
FORBID = "#![forbid(unsafe_code)]"
# The attributes that a definition of the three types may have unlisted.
PLAIN = re.compile(r"#\[(?:must_use\b.*|derive\(Debug,?\)|(?:allow|warn|deny|expect|doc)\b.*)\]")

TOKEN = re.compile(r"(?:r#)?(?P<word>\w+)|'\w+|->|==|=>|\S")
CLOSE = {"(": ")", "[": "]", "{": "}"}
# Words before `fn`, `struct` and the like; those that mark what is erased.
GHOST = {"spec", "proof", "axiom", "ghost", "tracked"}
BEFORE = GHOST | {"default", "const", "async", "unsafe", "extern", "exec", "open", "closed", "uninterp", "broadcast"}
TYPE = {"struct", "enum", "union"}
ITEM = TYPE | {"fn", "impl", "trait", "mod", "use", "type", "static", "const", "crate", "group", "global"}
# Where the signature of a function ends and what is proved of it begins.
CLAUSE = {"requires", "ensures", "recommends", "decreases", "returns", "by", "via", "when"}
CLAUSE |= {"opens_invariants", "no_unwind"}
# After a block of a contract: it goes on.
ON = CLAUSE | {"else", "is", "as", "matches", "implies"}
# In the body of a function or a constant: items that hold elsewhere too.
INSIDE = {"impl", "trait", "mod", "macro_rules", "include", "extern"}


class Unreadable(Exception):
    """The source has something that this script does not know."""


class Item:
    """An item: the words before it, its signature and its body, each a
    range of the file's tokens."""

    def __init__(self, source, block, kind, name, start):
        self.source, self.block, self.kind, self.name, self.start = source, block, kind, name, start
        self.attributes, self.public, self.erased = [], False, False
        self.head = self.back = self.body = range(0)

    def words(self, part):
        return [self.source.words[i] for i in part]

    def text(self):
        return self.source.text(range(self.start, self.head.stop))


class Source:
    """One file: its tokens, and the items it has at any depth but inside
    functions."""

    def __init__(self, name, text):
        self.name, self.code = name, verus_trusted.code(text)
        found = list(TOKEN.finditer(self.code))
        self.words = [match["word"] or match[0] for match in found]
        self.spans = [match.span() for match in found]
        self.pair, self.items = {}, []
        opened = []
        for i, word in enumerate(self.words):
            if word in CLOSE:
                opened.append(i)
            elif word in CLOSE.values():
                if not opened or CLOSE[self.words[opened[-1]]] != word:
                    self.unreadable(i)
                self.pair[opened.pop()] = i
        if opened:
            self.unreadable(opened[-1])
        self.read(0, len(self.words), None)

    def unreadable(self, i):
        i = min(i, len(self.words) - 1)
        line = self.code.count("\n", 0, self.spans[i][0]) + 1
        why = f"this script cannot read `{self.words[i]}` here: teach it, or write it plainer"
        raise Unreadable(f"{self.name}:{line}: {why}")

    def text(self, part):
        if not part:
            return ""
        return " ".join(self.code[self.spans[part.start][0] : self.spans[part.stop - 1][1]].split())

    def until(self, i, end, stops):
        """The first of `stops` from `i` on, outside brackets of any kind."""
        angles = 0
        while i < end:
            word = self.words[i]
            if angles <= 0 and word in stops:
                return i
            angles += (word == "<") - (word == ">")
            i = self.pair.get(i, i) + 1
        return self.unreadable(end)

    def read(self, i, end, block):
        while i < end:
            i = self.item(i, end, block)

    def item(self, i, end, block):
        words, attributes = self.words, []
        while i < end and words[i] == "#":
            bracket = i + 1 + (words[i + 1] == "!")
            if words[bracket] != "[":
                self.unreadable(i)
            attributes.append(range(i, self.pair[bracket] + 1))
            i = self.pair[bracket] + 1
        if i == end or words[i] == ";":
            return i + 1
        item = Item(self, block, None, None, i)
        item.attributes = [self.text(part) for part in attributes]
        if words[i] == "pub":
            item.public = True
            i += 1
            if words[i] == "(":
                i = self.pair[i] + 1
        while words[i] in BEFORE and not (words[i] == "const" and words[i + 1] not in BEFORE | {"fn"}):
            item.erased |= words[i] in GHOST
            i += 1
            if words[i] == "(":
                i = self.pair[i] + 1
        self.items.append(item)
        item.kind, after = words[i], i + 1
        if item.kind == "fn":
            return self.function(item, after, end)
        if item.kind in ("impl", "trait"):
            item.name = words[after]
            opening = self.until(after, end, {"{"})
            item.head = range(i, opening)
            self.read(opening + 1, self.pair[opening], item)
            return self.pair[opening] + 1
        if item.kind == "mod":
            item.name, item.head = words[after], range(i, after + 1)
            if words[after + 1] == "{":
                self.read(after + 2, self.pair[after + 1], block)
                return self.pair[after + 1] + 1
            return after + 1
        if item.kind == "{" and "extern" in words[item.start : i]:
            item.kind, item.head = "extern", range(i, i)
            return self.pair[i] + 1
        if item.kind in TYPE:
            item.name = words[after]
            stop = self.until(after, end, {";", "{"})
            item.head = range(i, after + 1)
            item.body = range(after + 1, self.pair.get(stop, stop) + 1)
            return item.body.stop
        if item.kind in ITEM or item.kind == "assume_specification":
            item.name = words[after]
            if item.name == "mut":
                item.name = words[after + 1]
            stop = after
            while stop < end and words[stop] != ";":
                # A constant with a contract has a block and no `;`.
                if words[stop] in CLAUSE and item.kind in ("const", "static"):
                    self.unreadable(stop)
                stop = self.pair.get(stop, stop) + 1
            if stop >= end and item.kind != "group":
                self.unreadable(i)
            item.head = range(i, stop)
            if item.kind == "group":
                item.head = range(i, after + 1)
                return self.pair[after + 1] + 1
            return stop + 1
        path = i
        while words[path + 1 : path + 3] == [":", ":"]:
            path += 3
        if path + 1 < end and words[path + 1] == "!" and re.fullmatch(r"\w+", item.kind):
            opening = path + 2 + (words[path] == "macro_rules")
            if opening not in self.pair:
                self.unreadable(i)
            if words[i:opening] == ["verus", "!"]:
                self.items.pop()
                self.read(opening + 1, self.pair[opening], block)
            else:
                item.kind, item.head = "macro", range(i, opening)
            return self.pair[opening] + 1
        return self.unreadable(i)

    def function(self, item, i, end):
        words, item.name = self.words, self.words[i]
        opening = self.until(i + 1, end, {"("})
        item.receiver = self.first(opening)
        i = self.pair[opening] + 1
        stop = self.until(i, end, CLAUSE | {"{", ";", "where"})
        item.back = range(i, stop)
        if words[stop] == "where":
            stop = self.until(stop + 1, end, CLAUSE | {"{", ";"})
        item.head = range(item.start, stop)
        # A contract can have blocks too. The body is the one that nothing
        # comes after, or a word or an attribute, with which an item
        # begins; after another, the expression or the contract goes on.
        contract, blocks = words[stop] in CLAUSE, False
        while words[stop] != ";":
            after = self.pair.get(stop, stop) + 1
            if words[stop] == "{":
                if not contract or after == end or re.match(r"[\w#:]", words[after]) and words[after] not in ON:
                    item.body = range(stop, after)
                    return after
                blocks = True
            stop = after
            if stop >= end:
                self.unreadable(stop)
        # A body with a `;` behind it, or a contract alone that has one.
        if blocks:
            self.unreadable(stop)
        return stop + 1

    def first(self, opening):
        """The tokens of the first parameter."""
        i = opening + 1
        while i < self.pair[opening] and self.words[i] != ",":
            i = self.pair.get(i, i) + 1
        return self.words[opening + 1 : i]


def fields(item):
    """The fields of a type that are not private."""
    source, i = item.source, item.body.start
    while i < item.body.stop:
        if source.words[i] == "pub":
            stop = i
            while source.words[stop] not in (",", ")", "}"):
                stop = source.pair.get(stop, stop) + 1
            yield source.text(range(i, stop))
            i = stop
        i += 1


def crossed(item):
    """Whether what is in the block of `item` is seen where a trait is."""
    if item is None:
        return False
    head = item.words(item.head)
    return item.kind == "trait" or "for" in head[: head.index("where") if "where" in head else None]


def means(item, part, names):
    """Whether the tokens name one of the types."""
    block = item.block
    own = block is not None and block.kind == "impl" and not names.isdisjoint(block.words(block.head))
    return any(word in names or own and word == "Self" for word in item.words(part)), own


def region_types(item, states):
    """The names that the type of the region has in an `impl` of a cut
    state: those inside `<...>` in its header, and those that a name for a
    cut state in its header stands for. Nothing elsewhere."""
    words = item.block.words(item.block.head) if item.block and item.block.kind == "impl" else []
    if states.keys().isdisjoint(words):
        return set()
    return inside_angles(words).union(*(states.get(word, set()) for word in words)) - TYPES


def inside_angles(words):
    """The words inside `<...>`."""
    depth, found = 0, set()
    for word in words:
        depth += (word == "<") - (word == ">")
        if depth > 0 and re.fullmatch(r"[A-Za-z_]\w*", word):
            found.add(word)
    return found


def one_type(item, states):
    """Whether the `impl` of `item` is of a cut state of one type of region,
    under whatever name: no parameter of the `impl` is in what it is of.
    There the region has a name of its own, which can be given others, so
    no method is told apart by what it names."""
    if not (item.block and item.block.kind == "impl"):
        return False
    words = item.block.words(item.block.head)
    after, params = 1, set()
    if words[1:2] == ["<"]:
        depth, opening = 0, False
        for after, word in enumerate(words[1:], 1):
            if opening and depth == 1 and word != "const" and re.fullmatch(r"[A-Za-z_]\w*", word):
                params.add(word)
            opening = word in ("<", ",")
            depth += (word == "<") - (word == ">")
            if not depth:
                break
        after += 1
    of = words[after:]
    of = of[: of.index("where")] if "where" in of else of
    return not states.keys().isdisjoint(of) and params.isdisjoint(of)


def opens(item, whole, lent, states):
    """Whether a function of a cut state can give out its region."""
    region = region_types(item, states)
    if not region.isdisjoint(item.words(whole)):
        return True
    head = item.words(item.head)
    generic = head[head.index("fn") + 2] == "<" or not {"impl", "fn"}.isdisjoint(head[head.index("fn") + 2 :])
    return generic and bool(region) and not lent.isdisjoint(item.words(item.body))


def hands_out(items):
    """What must be listed, as (file, block, item)."""
    # The names that stand for one of the types, and those of them that
    # stand for a cut state, whose `impl` can give out a region, each with
    # the names that its own definition gives the type of the region.
    names, states = set(TYPES), {STATE: set()}
    # Each name that comes to stand for one of the types can give others.
    while True:
        found, more, aliases = judge(items, names, states)
        if more <= names and all(found_in <= states.get(name, set()) and name in states for name, found_in in aliases.items()):
            return found
        names |= more
        for name, found_in in aliases.items():
            states[name] = states.get(name, set()) | found_in


def judge(items, names, states):
    found, more, aliases = [], set(), {}
    # What a function of a cut state reaches the region by.
    lent = {REGION} | {
        item.name
        for item in items
        if item.kind == "fn" and not item.erased and not region_types(item, states).isdisjoint(item.words(item.head))
    }

    def add(item, text=None, block=None):
        block = block or (item.block.source.text(item.block.head) if item.block else "-")
        found.append((item.source.name, block, text or item.text()))

    for item in items:
        if any(re.search(r"\bpath\b", attribute) for attribute in item.attributes):
            add(item, " ".join([*item.attributes, item.text()]))
        if item.erased:
            continue
        whole = range(item.head.start, item.body.stop) if item.body else item.head
        named, own = means(item, whole, names)
        words = item.words(whole)
        public = item.public or crossed(item.block)
        if item.kind in ("macro", "extern"):
            add(item)
        elif item.kind in ("fn", "const", "static"):
            hidden = "dyn" in item.words(item.head)
            changes = False
            if item.kind == "fn":
                hidden |= "impl" in item.words(item.back) or opens(item, whole, lent, states)
                changes = own and {"&", "mut", "self"} <= set(item.receiver)
            inside = item.words(item.body if item.kind == "fn" else item.head)
            of_one = item.kind == "fn" and one_type(item, states)
            if public and (named or changes or hidden or of_one) or not INSIDE.isdisjoint(inside):
                add(item)
            # Not `IntentMap::new` and its like, which are called by the
            # name of the type or on a map.
            if named and not (public and own) and item.name != "_":
                more.add(item.name)
        elif item.kind in TYPE and item.name in TYPES:
            for text in fields(item):
                add(item, text, item.text())
            for attribute in item.attributes:
                if not PLAIN.fullmatch(attribute):
                    add(item, f"{attribute} {item.text()}")
        elif item.kind == "use":
            for i, word in enumerate(words[:-2]):
                if words[i + 1] == "as" and words[i + 2] != "_" and (word in names or named and word == "self"):
                    more.add(words[i + 2])
                if words[i + 1] == "as" and words[i + 2] != "_" and word in states:
                    aliases.setdefault(words[i + 2], set()).update(states[word])
        elif item.kind in ("impl", "trait"):
            if not names.isdisjoint(words) and crossed(item):
                add(item)
        elif named and item.kind == "type" and crossed(item.block):
            add(item)
        elif named and (item.kind in TYPE or item.kind == "type"):
            more.add(item.name)
            if item.kind == "type" and not states.keys().isdisjoint(words):
                stood = inside_angles(words).union(*(states.get(word, set()) for word in words))
                aliases.setdefault(item.name, set()).update(stood)
    return found, more, aliases


def listed(text):
    """The rows (file, block, item) of the list, or None without one."""
    _, heading, rest = text.partition(f"\n{HEADING}\n")
    if not heading:
        return None
    row = re.compile(r"^\| `([^`]*)` \| `([^`]*)` \| `([^`]*)` \| *[^ |]", re.MULTILINE)
    return [tuple(cell.replace(r"\|", "|") for cell in cells) for cells in row.findall(rest.split("\n## ")[0])]


def main():
    default = pathlib.Path(__file__).resolve().parents[2] / "crates/skyzfs-proved"
    crate = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else default
    rows = listed((crate / "TRUSTED.md").read_text(encoding="utf-8"))
    if rows is None:
        print(f"{crate}: no section '{HEADING}' in TRUSTED.md")
        return 2
    try:
        sources = [
            Source(file.relative_to(crate).as_posix(), file.read_text(encoding="utf-8"))
            for file in sorted((crate / "src").rglob("*.rs"))
        ]
    except Unreadable as error:
        print(error)
        return 2
    items = [item for source in sources for item in source.items]
    defined = sorted(item.name for item in items if item.kind in TYPE and item.name in TYPES)
    if defined != sorted(TYPES):
        print(f"{crate}: src/ defines {defined}, and this script looks for one each of {sorted(TYPES)}")
        return 2
    there, named = collections.Counter(hands_out(items)), collections.Counter(rows)
    for file, block, text in (there - named).elements():
        cells = " | ".join(f"`{cell.replace('|', chr(92) + '|')}`" for cell in (file, block, text))
        print(f"{file}: `{text}` in `{block}` can hand out a token, a map or a cut state, and is not in TRUSTED.md.")
        print(f"  Make it private, or have it reviewed and add its row: | {cells} | why it may |")
    for file, block, text in (named - there).elements():
        print(f"TRUSTED.md: `{text}` in `{block}` is not in {file}: take the row out")
    safe = any(source.name == "src/lib.rs" and FORBID in source.code for source in sources)
    if not safe:
        print(f"src/lib.rs has no `{FORBID}`: unsafe code can make a token out of its bytes")
    if there != named or not safe:
        return 1
    print(f"TRUSTED.md names each of the {there.total()} places that can hand out a token, a map or a cut state")
    return 0


if __name__ == "__main__":
    sys.exit(main())
