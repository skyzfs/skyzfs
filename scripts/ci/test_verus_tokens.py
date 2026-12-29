#!/usr/bin/env python3
"""Tests of verus_tokens.py: each way out of the module `intent` for a
token or a map, and out of `state` for a cut state or its region, planted
in the crate as it is, is noticed; and the list and the source must agree
in both directions."""

import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest

import verus_tokens as tokens

CRATE = pathlib.Path(__file__).resolve().parents[2] / "crates/skyzfs-proved"
INTENT, FORMAT = "src/intent.rs", "src/intent/format.rs"
MAPS = "src/maps.rs"
STATE, CUTS, DISCARD = "src/state.rs", "src/state/cuts.rs", "src/state/discard.rs"
# Where a plant goes in: before the functions of a map, which is inside
# the macro `verus!`.
HERE = "impl IntentMap {\n    /// A new map"
# And before those of a cut state, in discard.rs: in the `impl` that is not
# proved, since there is one that is.
HERE_TOO = "#[cfg_attr(verus_keep_ghost, verifier::external)]\nimpl<R: Region> CutState<R> {\n"
# In state.rs too that `impl` stands twice. This stands once, between two
# items.
IN_STATE = "/// Whose a state is:"
TOKEN = "SyncToken { map: [0; 16], id: 1 }"


def in_the_type(text):
    return f"impl SyncToken {{\n    {text}\n}}\n"


# The defect T17 as it was planted for gate 1: a constructor, which the
# verifier and every test accepted.
FORGE = in_the_type("/// forged\n    pub fn forge(map: [u8; 16], id: u64) -> Self { Self { map, id } }")

# Each hands out a token or a map: what is planted, and what the check
# must say of it.
PLANTS = {
    "public": (FORGE, "pub fn forge(map: [u8; 16], id: u64) -> Self"),
    "in the crate": (in_the_type("pub(crate) fn forge() -> Self { todo!() }"), "pub(crate) fn forge()"),
    "in the module above": (in_the_type("pub(super) fn forge() -> Self { todo!() }"), "pub(super) fn forge()"),
    "in a path": (in_the_type("pub(in crate::intent) fn forge() -> Self { todo!() }"), "pub(in crate::intent) fn"),
    "free": (f"pub fn forge() -> SyncToken {{ {TOKEN} }}", "pub fn forge() -> SyncToken"),
    "const and unsafe": ("pub const unsafe fn forge() -> SyncToken { todo!() }", "pub const unsafe fn forge()"),
    "by its path": ("pub fn forge() -> crate::intent::SyncToken { todo!() }", "pub fn forge()"),
    "a raw name": ("pub fn forge() -> r#SyncToken { todo!() }", "pub fn forge()"),
    "a map": ("pub fn forge(m: &Shape) -> IntentMap { todo!() }", "pub fn forge(m: &Shape) -> IntentMap"),
    "Option": ("pub fn forge() -> Option<SyncToken> { None }", "pub fn forge()"),
    "Result": ("pub fn forge<T, E>(t: T) -> Result<(T, SyncToken), E> { todo!() }", "pub fn forge<T, E>(t: T)"),
    "Box": ("pub fn forge() -> Box<[SyncToken; 2]> { todo!() }", "pub fn forge()"),
    "a reference": ("pub fn forge<'a>() -> &'a mut SyncToken { todo!() }", "pub fn forge<'a>()"),
    "on lines of its own": (
        "pub fn forge(\n    a: u64, // why\n)\n -> SyncToken { todo!() }",
        "pub fn forge( a: u64, ) -> SyncToken",
    ),
    "with a contract": (
        "pub fn forge(a: bool) -> (t: SyncToken)\n    ensures if a { true } else { false },\n{ todo!() }",
        "pub fn forge(a: bool) -> (t: SyncToken)",
    ),
    "in a where": ("pub fn forge<F>(f: F) where F: FnOnce(SyncToken) { todo!() }", "pub fn forge<F>(f: F) where"),
    "a function given one": ("pub fn forge(f: impl FnOnce(SyncToken)) { todo!() }", "pub fn forge(f: impl"),
    "an out-parameter": (f"pub fn forge(out: &mut Option<SyncToken>) {{ *out = Some({TOKEN}); }}", "pub fn forge(out:"),
    "a token changed": (in_the_type("pub fn forge(&mut self) { self.id = 9; }"), "pub fn forge(&mut self)"),
    "a map changed": (
        "impl IntentMap { pub fn forge<'a>(&'a mut self) { self.begun = 0; } }",
        "pub fn forge<'a>(&'a mut self)",
    ),
    "self with a type": (
        in_the_type("pub fn forge(self: &mut Self) { self.id = 9; }"),
        "pub fn forge(self: &mut Self)",
    ),
    "in the body alone": (f"pub fn forge(v: &impl Sees) {{ v.see({TOKEN}); }}", "pub fn forge(v: &impl Sees)"),
    "by a private function": (
        f"fn made() -> SyncToken {{ {TOKEN} }}\n" + "pub fn forge(v: &impl Sees) { v.see(made()); }",
        "pub fn forge(v: &impl Sees)",
    ),
    "by a listed function": (
        f"pub fn made() -> SyncToken {{ {TOKEN} }}\npub fn forge(v: &impl Sees) {{ v.see(made()); }}",
        "pub fn forge(v: &impl Sees)",
    ),
    "an opaque type": ("pub fn forge() -> impl Sized { hidden() }", "pub fn forge() -> impl Sized"),
    "dyn Any": ("pub fn forge() -> Box<dyn core::any::Any> { hidden() }", "pub fn forge() -> Box<dyn"),
    "dyn Any, out": ("pub fn forge(out: &mut dyn core::any::Any) { hidden(out) }", "pub fn forge(out: &mut dyn"),
    "an alias": ("type Tok = Option<SyncToken>;\npub fn forge() -> Tok { None }", "pub fn forge() -> Tok"),
    "an alias of an alias": (
        "pub fn forge() -> Tik { None }\ntype Tik = Tok;\npub type Tok = Option<SyncToken>;",
        "pub fn forge() -> Tik",
    ),
    "use as": ("use self::SyncToken as Tok;\npub fn forge() -> Tok { todo!() }", "pub fn forge() -> Tok"),
    "use as, a raw name": ("use self::SyncToken as r#Tok;\npub fn forge() -> Tok { todo!() }", "pub fn forge() -> Tok"),
    "use as, in a group": (
        "use crate::intent::{Base as B, SyncToken as Tok};\npub fn forge() -> Tok { todo!() }",
        "pub fn forge() -> Tok",
    ),
    "a type around it": ("pub struct Held(SyncToken);\npub fn forge() -> Held { todo!() }", "pub fn forge() -> Held"),
    "a type with a public field": (
        "pub struct Held { pub token: SyncToken }\npub const HELD: Option<Held> = None;",
        "pub const HELD: Option<Held>",
    ),
    "an enum around it": (
        "pub enum Held { A { t: SyncToken } }\npub fn forge() -> Held { todo!() }",
        "pub fn forge() -> Held",
    ),
    "Default": ("impl Default for SyncToken { fn default() -> Self { todo!() } }", "impl Default for SyncToken"),
    "its function": ("impl Default for SyncToken { fn default() -> Self { todo!() } }", "`fn default() -> Self`"),
    "Clone": ("impl Clone for IntentMap { fn clone(&self) -> Self { todo!() } }", "impl Clone for IntentMap"),
    "Copy": ("impl Copy for SyncToken {}", "impl Copy for SyncToken"),
    "From": ("impl From<u64> for SyncToken { fn from(id: u64) -> Self { todo!() } }", "impl From<u64> for SyncToken"),
    "Into": ("impl Into<SyncToken> for u64 { fn into(self) -> SyncToken { todo!() } }", "impl Into<SyncToken> for u64"),
    "DerefMut": (
        "impl core::ops::DerefMut for SyncToken { fn deref_mut(&mut self) -> &mut u64 { &mut self.id } }",
        "fn deref_mut(&mut self) -> &mut u64",
    ),
    "an associated type": (
        "impl Iterator for Forge { type Item = SyncToken; fn next(&mut self) -> Option<Self::Item> { None } }",
        "type Item = SyncToken",
    ),
    "a trait's function": ("trait Forge { fn forge(&self) -> SyncToken; }", "fn forge(&self) -> SyncToken"),
    "a trait above it": (
        "pub trait Forge: Iterator<Item = SyncToken> {}",
        "pub trait Forge: Iterator<Item = SyncToken>",
    ),
    "a constant": (f"pub const FORGE: SyncToken = {TOKEN};", "pub const FORGE: SyncToken"),
    "a constant of the type": (in_the_type("pub const FORGE: Self = todo!();"), "pub const FORGE: Self"),
    "a constant function": (
        "fn forge() -> SyncToken { todo!() }\npub const FORGE: fn() -> SyncToken = forge;",
        "pub const FORGE: fn() -> SyncToken",
    ),
    "a static": ("pub static FORGE: std::sync::Mutex<Option<SyncToken>> = todo!();", "pub static FORGE"),
    "a static, hidden": ("pub static FORGE: &(dyn core::any::Any + Sync) = &hidden();", "pub static FORGE"),
    "a macro": ("macro_rules! forge { ($t:ident) => { impl Default for $t {} } }", "macro_rules! forge"),
    "a macro for items": ("thread_local! { static A: u64 = 1; }", "thread_local!"),
    "a macro after a contract": ("fn a() ensures true { }\nforge! { SyncToken }\nfn b() {}", "forge!"),
    "a macro of a path": ("a::forge!(SyncToken);", "a::forge!"),
    "another file": ('#[path = "/tmp/a.rs"]\nmod forge;', "#[path = ] mod forge"),
    "included": ('const A: u64 = include!("a.rs");', "const A: u64 = include!"),
    "in a private function": ("fn a() { impl Default for SyncToken {} }", "fn a()"),
    "in a constant": ("const _: () = { impl Default for SyncToken {} };", "const _: ()"),
    "extern": ('extern "C" { fn forge(); }', "extern"),
    "in a module": (
        "pub mod deep { use super::*; pub fn forge() -> SyncToken { todo!() } }",
        "pub fn forge() -> SyncToken",
    ),
}


def of_a_state(text):
    return f"impl<R: Region> CutState<R> {{\n    {text}\n}}\n"


# Each hands out a cut state made another way, or the region of one
# (rule C9).
STATE_PLANTS = {
    "a second way to make one": (
        of_a_state("pub fn forge(region: R, blocks: u64) -> Self { todo!() }"),
        "pub fn forge(region: R, blocks: u64) -> Self",
    ),
    "in the crate": (of_a_state("pub(crate) fn forge(region: R) -> Self { todo!() }"), "pub(crate) fn forge("),
    "in the module above": (of_a_state("pub(super) fn forge(r: R) -> Self { todo!() }"), "pub(super) fn forge("),
    "free": ("pub fn forge<S: Region>(region: S) -> CutState<S> { todo!() }", "pub fn forge<S: Region>(region: S)"),
    "from a file, checked by nobody": (
        "pub fn forge(at: &str) -> Result<CutState<Plane>, String> { todo!() }",
        "pub fn forge(at: &str)",
    ),
    "the region": (of_a_state("pub fn forge(self) -> R { self.region }"), "pub fn forge(self) -> R"),
    "the region, lent": (of_a_state("pub fn forge(&self) -> &R { &self.region }"), "pub fn forge(&self) -> &R"),
    "the region, lent to be changed": (
        of_a_state("pub fn forge(&mut self) -> &mut R { &mut self.region }"),
        "pub fn forge(&mut self) -> &mut R",
    ),
    "a copy of the region": (
        of_a_state("pub fn forge(&self) -> R where R: Clone { self.region.clone() }"),
        "pub fn forge(&self) -> R where R: Clone",
    ),
    "the region of an Option": (of_a_state("pub fn forge(&self) -> Option<&R> { todo!() }"), "pub fn forge(&self)"),
    "the region under another name": (
        "impl<S: Region> CutState<S> { pub fn forge(&self) -> &S { &self.region } }",
        "pub fn forge(&self) -> &S",
    ),
    "the region, lent by a name from a use": (
        "use self::CutState as Cuts;\nimpl<R: Region> Cuts<R> { pub fn forge(&self) -> &R { &self.region } }",
        "pub fn forge(&self) -> &R",
    ),
    "the region, lent by a type alias": (
        "type Cuts<R> = CutState<R>;\nimpl<R: Region> Cuts<R> { pub fn forge(&self) -> &R { &self.region } }",
        "pub fn forge(&self) -> &R",
    ),
    "the region, lent by an alias of one type": (
        "type PlaneState = CutState<Plane>;\nimpl PlaneState { pub fn forge(&self) -> &Plane { &self.region } }",
        "pub fn forge(&self) -> &Plane",
    ),
    "the region, lent by another name for an alias of one type": (
        "type PlaneState = CutState<Plane>;\nuse self::PlaneState as Held;\ntype Kept = Held;\n"
        "impl Kept { pub fn forge(&self) -> &Plane { &self.region } }",
        "pub fn forge(&self) -> &Plane",
    ),
    "the region of one type": (
        "impl CutState<Plane> { pub fn forge(&self) -> &Plane { &self.region } }",
        "pub fn forge(&self) -> &Plane",
    ),
    "the region, to a function given": (
        of_a_state("pub fn forge(&self, f: impl FnOnce(&R)) { f(&self.region) }"),
        "pub fn forge(&self, f: impl FnOnce(&R))",
    ),
    "the region, to a function pointer": (
        of_a_state("pub fn forge(&self, f: fn(&R)) { f(&self.region) }"),
        "pub fn forge(&self, f: fn(&R))",
    ),
    "the region, to anything that takes one": (
        of_a_state("pub fn forge<T: Takes>(&self, t: &T) { t.take(&self.region) }"),
        "pub fn forge<T: Takes>(&self, t: &T)",
    ),
    "the same, by impl": (
        of_a_state("pub fn forge(&self, t: &impl Takes) { t.take(&self.region) }"),
        "pub fn forge(&self, t: &impl Takes)",
    ),
    "the same, by a private function": (
        of_a_state(
            "fn lent(&self) -> &R { &self.region }\n    pub fn forge(&self, t: &impl Takes) { t.take(self.lent()) }"
        ),
        "pub fn forge(&self, t: &impl Takes)",
    ),
    "the region, as one that is hidden": (
        of_a_state("pub fn forge(&self) -> impl Region + '_ { todo!() }"),
        "pub fn forge(&self) -> impl Region",
    ),
    "the region, as dyn": (of_a_state("pub fn forge(&self) -> &dyn Region { &self.region }"), "pub fn forge(&self)"),
    "a word stored": (
        of_a_state("pub fn forge(&mut self, at: usize) { self.region.store(at, 0); }"),
        "pub fn forge(&mut self, at: usize)",
    ),
    "Deref": (
        "impl<R: Region> core::ops::Deref for CutState<R> { type Target = R; fn deref(&self) -> &R { todo!() } }",
        "impl<R: Region> core::ops::Deref for CutState<R>",
    ),
    "AsRef": (
        "impl<R: Region> AsRef<R> for CutState<R> { fn as_ref(&self) -> &R { &self.region } }",
        "fn as_ref(&self) -> &R",
    ),
    "Clone": ("impl<R: Region> Clone for CutState<R> { fn clone(&self) -> Self { todo!() } }", "impl<R: Region> Clone"),
    "Default": ("impl Default for CutState<Plane> { fn default() -> Self { todo!() } }", "impl Default for CutState"),
    "From": (
        "impl<R: Region> From<R> for CutState<R> { fn from(region: R) -> Self { todo!() } }",
        "impl<R: Region> From<R> for CutState<R>",
    ),
    "an alias": ("type Cuts = CutState<Plane>;\npub fn forge() -> Cuts { todo!() }", "pub fn forge() -> Cuts"),
    "a type around it": (
        "pub struct Holder<R: Region>(CutState<R>);\npub fn forge<R: Region>(r: R) -> Holder<R> { todo!() }",
        "pub fn forge<R: Region>(r: R) -> Holder<R>",
    ),
}

# The same for a change in what is there: file, from, to.
CHANGES = {
    "the number is public": (
        INTENT, "    id: u64,\n}", "    pub id: u64,\n}",
        "`pub id: u64` in `pub struct SyncToken`",
    ),
    "the map's token, in the crate": (
        INTENT,
        "    token: [u8; 16],\n    base: Option<Base>,",
        "    pub(crate) token: [u8; 16],\n    base: Option<Base>,",
        "`pub(crate) token: [u8; 16]` in `pub struct IntentMap`",
    ),
    "Default is derived": (
        INTENT,
        "#[derive(Debug)]\npub struct SyncToken",
        "#[derive(Debug, Default)]\npub struct SyncToken",
        "#[derive(Debug, Default)] pub struct SyncToken",
    ),
    "Clone is derived, under a cfg": (
        INTENT,
        "#[derive(Debug)]\npub struct IntentMap",
        "#[derive(Debug)]\n#[cfg_attr(unix, derive(Clone))]\npub struct IntentMap",
        "#[cfg_attr(unix, derive(Clone))] pub struct IntentMap",
    ),
    "a private function is no longer": (
        FORMAT,
        "fn header_into(shape: &Shape,",
        "pub(super) fn header_into(map: &mut IntentMap, shape: &Shape,",
        "pub(super) fn header_into(map: &mut IntentMap,",
    ),
    "the region is public": (
        STATE,
        "    region: R,\n    blocks: u64,",
        "    pub region: R,\n    blocks: u64,",
        "`pub region: R` in",
    ),
    "the region, in the crate": (
        STATE,
        "    region: R,\n    blocks: u64,",
        "    pub(crate) region: R,\n    blocks: u64,",
        "`pub(crate) region: R` in",
    ),
    "a cut state is made without a check": (
        STATE, "    fn over(region: R,", "    pub fn over(region: R,", "`pub fn over(",
    ),
    "a word is stored from outside": (
        STATE,
        "    fn store(&mut self, at: usize, value: u64) {\n        self",
        "    pub fn store(&mut self, at: usize, value: u64) {\n        self",
        "`pub fn store(&mut self,",
    ),
    "a listed function is generic now": (
        CUTS,
        "    pub fn flushed(&mut self, number: u64)",
        "    pub fn flushed<T: Takes>(&mut self, number: u64, t: &T)",
        "`pub fn flushed<T: Takes>(",
    ),
    "unsafe code is allowed": (
        "src/lib.rs", "#![forbid(unsafe_code)]", "#![deny(unsafe_code)]",
        "unsafe code can make",
    ),
}

# None of these hands one out.
HARMLESS = [
    "fn forge() -> SyncToken { todo!() }",
    in_the_type("fn forge(&mut self) {}"),
    in_the_type("pub fn number(&self) -> u64 { self.id }"),
    "impl IntentMap { pub fn is_running(&self) -> bool { self.running } }",
    "impl Shape { pub fn doubled(&mut self) -> Self { *self } }",
    "// pub fn forge() -> SyncToken\n/* pub fn forge() -> SyncToken {} */",
    'pub fn said() -> &\'static str { "a SyncToken" }',
    "pub open spec fn of(map: IntentMap) -> SyncToken;",
    "pub proof fn of(tracked map: &mut IntentMap) ensures true { }",
    "pub ghost struct Ends { token: SyncToken }\npub fn ends(e: Ghost<Ends>) {}",
    "type Tok = SyncToken;",
    # A name of its own: the check goes by names, and `state.rs` has a `Held`.
    "struct Holder { token: SyncToken }",
    "pub use self::SyncToken as Tok;",
    "pub fn largest(a: u64) -> (b: u64)\n    ensures b == if a > 1 { a } else { 1 }, a >= 1,\n    decreases a,\n{ a }",
]

# Nor of these: what a cut state says, its private functions, and what has
# a region that is no cut state's.
STATE_HARMLESS = [
    of_a_state("fn forge(region: R) -> Self { todo!() }"),
    of_a_state("fn forge(&mut self) -> &mut R { &mut self.region }"),
    of_a_state("pub fn number(&self) -> u64 { self.region.load(3) }"),
    of_a_state("pub fn numbers(&self, limit: usize) -> Vec<u64> { vec![self.region.load(limit)] }"),
    of_a_state("pub fn first(&self, of: impl Fn(u64) -> bool) -> bool { of(self.blocks) }"),
    "pub fn sum<S: Region>(region: &S) -> u64 { region.load(0) + region.load(1) }",
    "impl Clone for Plane { fn clone(&self) -> Self { todo!() } }",
    'pub fn said() -> &\'static str { "a CutState and its region" }',
]

# What the script cannot follow is an error and not a pass.
UNREADABLE = [
    "forge SyncToken;",
    "pub exec const FORGE: u64 ensures FORGE == 5 { 5 }\npub fn forge() -> SyncToken { todo!() }\nconst A: u64 = 1;",
    "fn a() ensures true { }\n::vstd::forge! { SyncToken }\nfn b() {}",
    f"pub fn forge(v: &impl Sees) ensures true {{ v.see({TOKEN}); }};",
    "pub fn a(b: u64 {}",
]


class Crate(unittest.TestCase):
    """On a copy of the crate, with a list that agrees."""

    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.crate = pathlib.Path(held.name)
        shutil.copytree(CRATE / "src", self.crate / "src")
        shutil.copy(CRATE / "TRUSTED.md", self.crate)

    def check(self):
        run = subprocess.run(
            [sys.executable, tokens.__file__, self.crate], capture_output=True, text=True, check=False
        )
        self.assertEqual(run.stderr, "")
        return run.returncode, run.stdout

    def changed(self, file, old, new):
        """The check's answer with that one change made."""
        path = self.crate / file
        text = path.read_text(encoding="utf-8")
        self.assertEqual(text.count(old), 1, old)
        path.write_text(text.replace(old, new), encoding="utf-8")
        try:
            return self.check()
        finally:
            path.write_text(text, encoding="utf-8")

    def planted(self, text):
        return self.changed(INTENT, HERE, f"{text}\n\n{HERE}")

    def planted_in_state(self, text):
        return self.changed(STATE, IN_STATE, f"{text}\n\n{IN_STATE}")

    def test_the_crate_as_it_is_agrees(self):
        self.assertEqual(self.check()[0], 0)

    def test_the_constructor_of_t17_fails(self):
        status, said = self.planted(FORGE)
        self.assertEqual(status, 1)
        self.assertIn("`pub fn forge(map: [u8; 16], id: u64) -> Self` in `impl SyncToken` can hand out", said)

    def test_each_way_out_fails(self):
        for name, (text, noticed) in PLANTS.items():
            with self.subTest(name):
                status, said = self.planted(text)
                self.assertEqual(status, 1, said)
                self.assertTrue(any(noticed in line for line in said.splitlines() if "can hand out" in line), said)

    def test_each_way_out_for_a_cut_state_or_its_region_fails(self):
        for name, (text, noticed) in STATE_PLANTS.items():
            with self.subTest(name):
                status, said = self.planted_in_state(text)
                self.assertEqual(status, 1, said)
                self.assertTrue(any(noticed in line for line in said.splitlines() if "can hand out" in line), said)

    def test_a_way_out_in_the_module_of_the_discards_fails(self):
        # Another file, whose `impl` sees the state's private fields.
        status, said = self.changed(DISCARD, HERE_TOO, f"{HERE_TOO}    pub fn forge(self) -> R {{ self.region }}\n")
        self.assertEqual(status, 1, said)
        self.assertIn("src/state/discard.rs: `pub fn forge(self) -> R` in `impl<R: Region> CutState<R>`", said)

    def test_a_region_lent_under_another_name_of_its_type_fails(self):
        # An `impl` of a cut state of one type: its every method is listed,
        # whatever it names.
        for head, result in (
            ("type Storage = Plane;\nimpl CutState<Plane>", "&Storage"),
            ("use self::Plane as Storage;\nimpl CutState<Plane>", "&Storage"),
            ("type Storage = Plane;\nimpl CutState<Storage>", "&Plane"),
            ("use self::Plane as Storage;\nimpl CutState<Storage>", "&Plane"),
            ("type Storage = Plane;\nimpl<> CutState<Plane>", "&Storage"),
            # The same under a name for that one type, with the region under
            # another name and with nothing named that tells of a region.
            ("type Storage = Plane;\ntype Cuts = CutState<Plane>;\nimpl Cuts", "&Storage"),
            ("type Cuts = CutState<Plane>;\ntype Storage = Plane;\ntype Held = Cuts;\nimpl Held", "&Storage"),
            ("type Cuts = CutState<Plane>;\nimpl Cuts", "Vec<u64>"),
        ):
            with self.subTest(head):
                method = f"pub(super) fn forge(&self) -> {result} {{ &self.region }}"
                status, said = self.changed(DISCARD, HERE_TOO, f"{HERE_TOO}}}\n{head} {{ {method} }}\nimpl<R: Region> CutState<R> {{\n")
                self.assertEqual(status, 1, said)
                self.assertIn(f"`pub(super) fn forge(&self) -> {result}`", said)

    def test_what_hands_out_no_cut_state_passes(self):
        for text in STATE_HARMLESS:
            with self.subTest(text):
                status, said = self.planted_in_state(text)
                self.assertEqual(status, 0, said)

    def test_the_region_of_a_type_that_is_no_cut_state_is_left_alone(self):
        # The rule on regions is the cut state's: the two types of
        # `intent` have none, and are watched as before.
        text = "struct Kept<R> { region: R }\nimpl<R> Kept<R> { pub fn all(&self) -> &R { &self.region } }"
        status, said = self.planted(text)
        self.assertEqual(status, 0, said)

    def test_a_function_that_only_the_second_name_gives_away_fails(self):
        # The name is made in one file and used in another.
        (self.crate / MAPS).write_text(
            (self.crate / MAPS).read_text(encoding="utf-8") + "\npub fn forge() -> crate::intent::Tok { todo!() }\n",
            encoding="utf-8",
        )
        self.assertEqual(self.check()[0], 0)
        status, said = self.planted("pub type Tok = SyncToken;")
        self.assertEqual(status, 1)
        self.assertIn("src/maps.rs: `pub fn forge() -> crate::intent::Tok`", said)

    def test_each_change_that_opens_one_fails(self):
        for name, (file, old, new, noticed) in CHANGES.items():
            with self.subTest(name):
                status, said = self.changed(file, old, new)
                self.assertEqual(status, 1, said)
                self.assertIn(noticed, said)

    def test_what_hands_out_none_passes(self):
        for text in HARMLESS:
            with self.subTest(text):
                status, said = self.planted(text)
                self.assertEqual(status, 0, said)

    def test_source_that_cannot_be_read_is_an_error(self):
        for text in UNREADABLE:
            with self.subTest(text):
                status, said = self.planted(text)
                self.assertEqual(status, 2, said)
                self.assertIn("src/intent.rs:", said)

    def test_the_three_types_must_be_there(self):
        # Under another name each would go unwatched.
        status, said = self.changed(INTENT, "pub struct SyncToken {", "pub struct Ticket {")
        self.assertEqual(status, 2)
        self.assertIn("one each of", said)
        status, said = self.changed(STATE, "pub struct CutState<R: Region> {", "pub struct Cuts<R: Region> {")
        self.assertEqual(status, 2)
        self.assertIn("one each of", said)

    def test_the_row_that_it_prints_is_the_one_that_it_takes(self):
        text = "pub fn forge(f: impl Fn(u64) -> u64) -> [SyncToken; 1 | 2] { todo!() }"
        _, said = self.planted(text)
        (row,) = [line.partition("add its row: ")[2] for line in said.splitlines() if "add its row: " in line]
        listed = f"\n{tokens.HEADING}\n"
        text_of_list = (self.crate / "TRUSTED.md").read_text(encoding="utf-8")
        with_row = text_of_list.replace(listed, f"{listed}\n{row}\n")
        self.assertNotEqual(text_of_list, with_row)
        (self.crate / "TRUSTED.md").write_text(with_row, encoding="utf-8")
        self.assertEqual(self.planted(text)[0], 0)
        # The row alone, a second function like it, or no reason: no.
        status, said = self.check()
        self.assertEqual(status, 1)
        self.assertIn("take the row out", said)
        self.assertEqual(self.planted(f"{text}\nmod b {{ {text} }}")[0], 1)
        without = with_row.replace("| why it may |", "| |")
        self.assertNotEqual(without, with_row)
        (self.crate / "TRUSTED.md").write_text(without, encoding="utf-8")
        self.assertEqual(self.planted(text)[0], 1)

    def test_a_row_whose_function_is_gone_fails(self):
        begin = "pub fn sync_begin(&mut self)"
        status, said = self.changed(INTENT, begin, "fn sync_begin(&mut self)")
        self.assertEqual(status, 1)
        self.assertIn(f"TRUSTED.md: `{begin} -> (token: Option<SyncToken>)` in `impl IntentMap` is not in", said)

    def test_a_list_that_cannot_be_read_is_an_error(self):
        self.assertEqual(self.changed("TRUSTED.md", tokens.HEADING, "## Another")[0], 2)


class Reading(unittest.TestCase):
    def test_every_function_of_the_crate_is_read(self):
        # Each `fn` with a name, but for those inside a function.
        for file in sorted((CRATE / "src").rglob("*.rs")):
            source = tokens.Source(file.name, file.read_text(encoding="utf-8"))
            there = [name for word, name in zip(source.words, source.words[1:]) if word == "fn" and name[0].isalpha()]
            self.assertEqual([item.name for item in source.items if item.kind == "fn"], there, file)


if __name__ == "__main__":
    unittest.main()
