#!/usr/bin/env python3
"""Plants the defects of stage2-defects.md, one at a time.

    stage2-defects.py list
    stage2-defects.py check REPO          every edit applies, to code as at 319ce00f (68ec2671 from CS312)
    stage2-defects.py plant REPO ID       edit REPO's files in place

An edit is (function, old text, new text): the text must occur in that
function, and its first occurrence there is replaced. Several edits make
one defect where two places change.
"""
import re, sys
S = "crates/skyzfs-local/src/inplace/state.rs"
P = "crates/skyzfs-local/src/inplace/state/discard.rs"
H = "crates/skyzfs-local/src/inplace/hydrate.rs"
I = "crates/skyzfs-local/src/inplace.rs"
D = []  # (id, section, file, label, edits, words)

def sec(name):
    global SEC
    SEC = name

def add(label, words, *edits, file=S):
    e = list(edits)
    if e and isinstance(e[0], str):
        e = [tuple(e)]
    e = [(label.split(",")[0].strip(), *x) if len(x) == 2 else x for x in e]
    D.append((f"CS{len(D)+1:03}", SEC, file, label, e, words))

def d(label, words, *edits):
    add(label, words, *edits, file=P)

# ---------------------------------------------------------------- layout
sec("a")
add("STATE_ID", "the state's name lies over the last held cut's last word",
    ("mod at", "CUTS + HELD * CUT_WORDS", "CUTS + HELD * CUT_WORDS - 1"))
add("HEADER", "the maps begin at the state's name (`+ 2` left out)",
    ("mod at", "STATE_ID + 2", "STATE_ID"))
add("NEWEST_SEL", "the newest cut's slots lie over the mark's second slot",
    ("mod at", "MARK + 2 * STATE_WORDS", "MARK + STATE_WORDS"))
add("words_of", "the hole set not counted in the size",
    "words + HOLE_HEADER + hole_words(blocks)", "words")
add("words_of", "one record too few in the size",
    "records * RECORD_WORDS", "(records - 1) * RECORD_WORDS")
add("holes_base", "the hole set lies over the last record",
    "capacity * RECORD_WORDS", "(capacity - 1) * RECORD_WORDS")
add("records_for", "a bound under a block has room for no record (`.max(1)` left out)",
    ".max(1)", "")
add("held_at", "a cut's `lo` is read in 16 bits (wrong above 65,535 cuts)",
    "lo: map >> LO_SHIFT", "lo: (map >> LO_SHIFT) & 0xffff")
add("record_plan", "a record's epochs are kept in 16 bits each (wrong above 65,535 cuts)",
    "copy.lo | (plan.epoch << 32)", "(copy.lo & 0xffff) | ((plan.epoch & 0xffff) << 32)")
add("count", "the count is read in 16 bits", "((1 << OPEN_SHIFT) - 1)", "0xffff")
# ---------------------------------------------------------------- begin
sec("b")
add("begin_marked", "only the header is zeroed: a map keeps the bits an earlier state left",
    "if region.load(i) != 0 {", "if i < at::HEADER && region.load(i) != 0 {")
add("begin_marked", "the region is zeroed from its end, the old magic last",
    "for i in 0..region.words() {", "for i in (0..region.words()).rev() {")
add("begin_marked", "the magic is stored first",
    "region.store(at::VERSION, version);", "region.store(at::MAGIC, MAGIC); region.store(at::VERSION, version);")
add("begin_marked", "always of version 3, whatever the region's length",
    "if region.words() >= words_of(VERSION, blocks, capacity)", "if region.words() >= at::HEADER")
add("begin_marked", "the state's name is not stored",
    "region.store(at::STATE_ID + i, word);", "")
add("begin_marked", "the start token is not stored",
    "region.store(at::START + i, word);", "")
add("begin_marked", "the open map's second part is left at 0 (it names map 0)",
    "region.store(at::OPEN_ALSO, NO_MAP);", "")
add("begin_marked", "the whole volume is not marked", "region.store(at::WHOLE, 1);", "")
add("begin_marked", "the whole mark names epoch 2", "region.store(at::WHOLE, 1);", "region.store(at::WHOLE, 2);")
add("begin_marked", "the whole mark is stored after the magic",
    ("begin_marked", "region.store(at::WHOLE, 1);", ""),
    ("begin_marked", "region.store(at::MAGIC, MAGIC);",
     "region.store(at::MAGIC, MAGIC); if changed.is_none() || whole { region.store(at::WHOLE, 1); }"))
add("begin_marked", "a state begun from an intent map is marked whole too",
    "if changed.is_none() || whole {", "if changed.is_none() || whole || !whole {")
add("begin_marked", "a `cache` volume's state is not marked whole",
    "if changed.is_none() || whole {", "if changed.is_none() {")
add("begin_marked", "the changed blocks are put in the open map after the magic",
    ("begin_marked", "maps.insert_range(&mut region, 0, first, count);", "let _ = (&maps, first, count);"),
    ("begin_marked", "region.store(at::MAGIC, MAGIC);",
     "region.store(at::MAGIC, MAGIC); for &(first, count) in changed.unwrap_or(&[]) { Maps::new(at::HEADER as u32, blocks).insert_range(&mut region, 0, first, count); }"))
add("begin_marked", "only the first range of the changed blocks is taken",
    "for &(first, count) in changed {", "for &(first, count) in changed.iter().take(1) {")
add("begin_marked", "the changed blocks go into map 1, which nothing names",
    "maps.insert_range(&mut region, 0, first, count);", "maps.insert_range(&mut region, 1, first, count);")
add("begin_marked", "the hole set is recorded though only `changed` counts",
    "(None, Some(holes), true)", "(_, Some(holes), true)")
add("begin_marked", "the hole set is stored after the magic",
    ("begin_marked", "region.store(base, Holes::Held.code());", ""),
    ("begin_marked", "region.store(at::MAGIC, MAGIC);",
     "region.store(at::MAGIC, MAGIC); if changed.is_none() && holes.is_some() && version >= 3 { region.store(holes_base(blocks, capacity), Holes::Held.code()); }"))
add("begin_marked", "the count of hole chunks counts words",
    "chunks += u64::from(word.count_ones());", "chunks += 1;")
add("hole_bits", "a chunk that is a hole in part at its beginning counts",
    "first.div_ceil(HOLE_BLOCKS)", "first / HOLE_BLOCKS")
add("hole_bits", "a chunk that is a hole in part at its end counts",
    "(chunk * HOLE_BLOCKS + HOLE_BLOCKS).min(blocks) <= end", "chunk * HOLE_BLOCKS < end")
add("hole_bits", "the last, shorter chunk never counts",
    "(chunk * HOLE_BLOCKS + HOLE_BLOCKS).min(blocks) <= end", "chunk * HOLE_BLOCKS + HOLE_BLOCKS <= end")
add("begin_present", "the state is not marked `present_only`",
    "state.hold_present_only(true);", "state.hold_present_only(false);")
# ---------------------------------------------------------------- check, view, take up
sec("c")
add("check", "the magic is not checked", "region.load(at::MAGIC) != MAGIC", "region.load(at::MAGIC) == 1")
add("check", "version 1 is read", "(OLDEST_READ..=VERSION)", "(1..=VERSION)")
add("check", "a later version is read", "(OLDEST_READ..=VERSION)", "(OLDEST_READ..=VERSION + 1)")
add("check", "the volume's size is not checked", "region.load(at::BLOCKS) != blocks", "region.load(at::BLOCKS) == u64::MAX")
add("check", "the region's length is not checked against its records",
    "region.words() < words_of(version, blocks, capacity)", "region.words() < at::HEADER")
add("check", "flag `IDENTITY_UNCHECKED`", "!mutants.has(Mutants::IDENTITY_UNCHECKED)", "mutants.has(Mutants::IDENTITY_UNCHECKED)")
add("check", "flag `BOOT_UNCHECKED`", "!mutants.has(Mutants::BOOT_UNCHECKED)", "mutants.has(Mutants::BOOT_UNCHECKED)")
add("check", "flag `START_UNCHECKED`", "!mutants.has(Mutants::START_UNCHECKED)", "mutants.has(Mutants::START_UNCHECKED)")
add("check", "only the first eight bytes of the volume's identity are compared",
    "words(at::IDENTITY) != id_words(owner.volume)", "words(at::IDENTITY)[0] != id_words(owner.volume)[0]")
add("check", "only the first eight bytes of the boot id are compared",
    "words(at::BOOT) != id_words(owner.boot)", "words(at::BOOT)[0] != id_words(owner.boot)[0]")
add("check", "only the first eight bytes of the start token are compared",
    "words(at::START) != id_words(owner.start)", "words(at::START)[0] != id_words(owner.start)[0]")
add("view", "the records are not indexed (`index` left out)", "state.index();", "")
add("take_up", "the new token is not stored", "self.store(at::START + i, word);", "let _ = (i, word);")
add("take_up", "the token is stored after `settle`",
    ("take_up", "for (i, word) in id_words(start).into_iter().enumerate() {\n            self.store(at::START + i, word);\n        }\n        self.settle();",
     "self.settle();\n        for (i, word) in id_words(start).into_iter().enumerate() {\n            self.store(at::START + i, word);\n        }"))
add("take_up", "the state's name is stored again with the token",
    "self.store(at::START + i, word);", "self.store(at::START + i, word); self.store(at::STATE_ID + i, word);")
add("take_up", "`settle` is left out", "self.settle();", "")
add("index", "the last record is not read", "(0..self.capacity).rev()", "(0..self.capacity - 1).rev()")
add("index", "a slot that holds a record is free too",
    "Some(record) => self.by_block.entry(record.block).or_default().push(index),",
    "Some(record) => { self.by_block.entry(record.block).or_default().push(index); self.free_records.insert(0, index); }")
# ---------------------------------------------------------------- epochs, whole, mark, newest
sec("d")
add("epoch", "the open epoch is the newest cut's", "self.count() + 1", "self.count().max(1)")
add("is_whole", "`whole >= lo`: the cut after the whole one is whole too", "whole > cut.lo", "whole >= cut.lo")
add("is_whole", "`whole < number`: the cut of that very epoch is not whole", "whole <= cut.number", "whole < cut.number")
add("is_whole", "the upper end left out: a cut held before the mark is whole", " && whole <= cut.number", "")
add("counts_every_block", "`present_only` ignored", "!self.present_only && ", "")
add("is_whole_cut", "asks `counts_every_block`: a `cache` volume's first cut is not said to be whole",
    "self.is_whole(&h.cut)", "self.counts_every_block(&h.cut)")
add("put_double", "the state is written into the slot in use",
    "== 1 { 2 } else { 1 }", "== 1 { 1 } else { 2 }")
add("put_double", "the selector is stored before the state",
    "self.put_state(base, state);\n        self.store(sel, next | flags);", "self.store(sel, next | flags);\n        self.put_state(base, state);")
add("put_double", "the selector is compared with its flag in it (the slot in use is written once the newest cut opens as itself)",
    "self.load(sel) & SEL_SLOT == 1", "self.load(sel) == 1")
add("put_state", "only the first word of the root block pointer is kept",
    "state.root.iter().enumerate()", "state.root.iter().enumerate().take(1)")
add("put_newest", "the flag \"opens as itself\" is always stored", "if itself { NEWEST_ITSELF } else { 0 }", "if itself || !itself { NEWEST_ITSELF } else { 0 }")
add("freeze", "the newest cut's state is not recorded", "self.put_newest(state, itself);", "")
add("freeze", "the newest cut's state is recorded before the count's store",
    ("freeze", "self.store(base, number);", "self.put_newest(state, itself); self.store(base, number);"))
add("freeze", "the mark is not cleared", "self.set_mark(None);", "")
add("freeze", "the mark is cleared before the count's store",
    ("freeze", "self.store(base, number);", "if self.mark().as_ref() == Some(state) { self.set_mark(None); } self.store(base, number);"))
add("freeze", "the mark is cleared whatever state it holds", "if self.mark().as_ref() == Some(state) {", "if self.mark().is_some() {")
add("freeze", "the mark is cleared when its group is the cut's (the root not compared)",
    "self.mark().as_ref() == Some(state)", "self.mark().is_some_and(|mark| mark.txg == state.txg)")
# ---------------------------------------------------------------- held cuts and maps
sec("e")
add("held_at", "a cut recorded and not counted is held", "number == 0 || number > self.count()", "number == 0")
add("holds", "in the order of their slots, not of their numbers", "held.sort_by_key(|h| h.cut.number);", "held.sort_by_key(|h| h.entry);")
add("next_lo", "the oldest held cut's number", ".last()", ".first()")
add("next_lo", "the newest held cut's `lo`", "Some(cut) => cut.number", "Some(cut) => cut.lo")
add("next_lo", "with none held, the count (what an abandoned or failed cut gave the open map is not said)",
    "self.load(at::OPEN_LO)", "self.count()")
add("in_parts", "the second part is not looked at",
    ".is_some_and(|also| self.maps.contains(&self.region, also, block))", ".is_some_and(|also| also > MAPS && self.maps.contains(&self.region, also, block))")
add("owned", "the open map is not counted", "std::iter::once(self.open()).chain(self.holds().into_iter().map(|h| h.parts))",
    "self.holds().into_iter().map(|h| h.parts)")
add("owned", "second parts are not counted", "std::iter::once(parts.first).chain(parts.also)", "std::iter::once(parts.first)")
add("owned", "held cuts' second parts are not counted (the open map's is)",
    "self.holds().into_iter().map(|h| h.parts)", "self.holds().into_iter().map(|h| Parts { also: None, ..h.parts })")
add("let_go", "a map still named is cleared too", "!self.owned()[map]", "(map < MAPS)")
add("let_go", "flag `MAP_NOT_CLEARED`", "!self.mutants.has(Mutants::MAP_NOT_CLEARED)", "self.mutants.has(Mutants::MAP_NOT_CLEARED)")
add("set_parts", "the open map's second part is stored before its first, and `finish` names the larger map alone at once",
    ("set_parts", "if open.first != parts.first {\n                    let count = self.count();\n                    self.store(at::COUNT, count | ((parts.first as u64) << OPEN_SHIFT));\n                }\n                if open.also != parts.also {\n                    let also = parts.also.map_or(NO_MAP, |also| also as u64);\n                    self.store(at::OPEN_ALSO, also);\n                }",
     "if open.also != parts.also {\n                    let also = parts.also.map_or(NO_MAP, |also| also as u64);\n                    self.store(at::OPEN_ALSO, also);\n                }\n                if open.first != parts.first {\n                    let count = self.count();\n                    self.store(at::COUNT, count | ((parts.first as u64) << OPEN_SHIFT));\n                }"),
    ("finish", "if heir == Heir::Open && large != parts.first {", "if heir == Heir::Open && large == MAPS {"))
add("finish", "the larger map is named alone before the move",
    ("finish", "self.maps.move_into(&mut self.region, small, large);", "self.set_parts(heir, Parts { first: large, also: None }); self.maps.move_into(&mut self.region, small, large);"))
add("finish", "the smaller part is not moved", "self.maps.move_into(&mut self.region, small, large);", "")
add("finish", "the larger part is moved into the smaller", "<= self.maps.weight(&self.region, parts.first)", "> self.maps.weight(&self.region, parts.first)")
add("finish", "a map that is both parts is moved into itself (which clears it)",
    "let large = if also == parts.first {", "let large = if also == parts.first && also > MAPS {")
add("finish", "the changed blocks move before the discards are masked",
    "self.take_discards(parts.first, also, small, large);\n            self.maps.move_into(&mut self.region, small, large);",
    "self.maps.move_into(&mut self.region, small, large);\n            self.take_discards(parts.first, also, small, large);")
add("finish", "the discards do not move", "self.take_discards(parts.first, also, small, large);", "")
add("give", "a taking of the donor's own is not finished first", "self.finish(Heir::Cut(donor.cut.number));", "")
add("give", "a taking the heir has under way is not finished first, and its second part would be lost",
    "if !taken {\n            self.finish(heir);", "if !taken {")
add("give", "`taken` is always false: a taking found at a start is begun again",
    "parts.also == Some(donor.parts.first)", "parts.also == Some(MAPS)")
add("give", "the heir keeps its own `lo`", "held.cut.lo.min(donor.cut.lo)", "held.cut.lo")
add("give", "the heir's `lo` is lowered in a store of its own, before the map is named",
    "self.store(\n                            Self::cut_base(held.entry) + 1,\n                            parts.with_lo(",
    "self.store(Self::cut_base(held.entry) + 1, held.parts.with_lo(held.cut.lo.min(donor.cut.lo)));\n                        self.store(\n                            Self::cut_base(held.entry) + 1,\n                            parts.with_lo(")
add("give", "the map is named first, the heir's `lo` lowered in a store after it",
    "self.store(\n                            Self::cut_base(held.entry) + 1,\n                            parts.with_lo(",
    "self.store(Self::cut_base(held.entry) + 1, parts.with_lo(held.cut.lo));\n                        self.store(\n                            Self::cut_base(held.entry) + 1,\n                            parts.with_lo(")
add("give", "the open map's `lo` is not stored", "self.store(at::OPEN_LO, donor.cut.lo);", "")
add("give", "the open map's `lo` becomes the donor's number", "self.store(at::OPEN_LO, donor.cut.lo);", "self.store(at::OPEN_LO, donor.cut.number);")
add("give", "the open map names the donor's map before its `lo` is stored",
    "if self.held().len() == 1 {\n                        self.store(at::OPEN_LO, donor.cut.lo);\n                    }\n                    self.store(at::OPEN_ALSO, donor.parts.first as u64);",
    "let last = self.held().len() == 1;\n                    self.store(at::OPEN_ALSO, donor.parts.first as u64);\n                    if last {\n                        self.store(at::OPEN_LO, donor.cut.lo);\n                    }")
add("give", "the donor goes before the heir names its map",
    ("give", "if !taken {\n            self.finish(heir);", "if !taken {\n            self.finish(heir); let last = self.held().len() == 1; self.drop_cut(donor.cut.number);"),
    ("give", "if self.held().len() == 1 {", "if last {"))
add("give", "the donor stays held until the move is done",
    "self.drop_cut(donor.cut.number);\n        self.finish(heir);", "self.finish(heir);\n        self.drop_cut(donor.cut.number);")
add("give", "the taking is left unfinished (two parts)", "self.drop_cut(donor.cut.number);\n        self.finish(heir);", "self.drop_cut(donor.cut.number);")
# ---------------------------------------------------------------- freeze and flush
sec("f")
add("freeze", "flag `FREEZE_SPLIT`: the count moves before the record",
    ("freeze", "if self.mutants.has(Mutants::FREEZE_SPLIT) {", "if !self.mutants.has(Mutants::FREEZE_SPLIT) {"),
    ("freeze", "if !self.mutants.has(Mutants::FREEZE_SPLIT) {\n            self.store(at::COUNT, next);\n        }\n        if self.more", "if self.mutants.has(Mutants::FREEZE_SPLIT) {\n            self.store(at::COUNT, next);\n        }\n        if self.more"))
add("freeze", "the cut's map word is stored after the count",
    ("freeze", "self.store(\n            base + 1,\n            Parts {\n                first: open,\n                also: None,\n            }\n            .with_lo(lo),\n        );", ""),
    ("freeze", "if self.more.has(MoreMutants::DISCARD_NOT_FROZEN)", "self.store(base + 1, Parts { first: open, also: None }.with_lo(lo));\n        if self.more.has(MoreMutants::DISCARD_NOT_FROZEN)"))
add("freeze", "the cut's phase is stored after the count",
    ("freeze", "self.store(base + 2, Phase::Flushing.code());", ""),
    ("freeze", "if self.more.has(MoreMutants::DISCARD_NOT_FROZEN)", "self.store(base + 2, Phase::Flushing.code());\n        if self.more.has(MoreMutants::DISCARD_NOT_FROZEN)"))
add("freeze", "whether the cut opens as itself is stored after the count",
    ("freeze", "self.store(base + 3, u64::from(itself));", ""),
    ("freeze", "if self.more.has(MoreMutants::DISCARD_NOT_FROZEN)", "self.store(base + 3, u64::from(itself));\n        if self.more.has(MoreMutants::DISCARD_NOT_FROZEN)"))
add("freeze", "the cut's state is stored after the count",
    ("freeze", "self.put_state(base + 4, state);", ""),
    ("freeze", "if self.more.has(MoreMutants::DISCARD_NOT_FROZEN)", "self.put_state(base + 4, state);\n        if self.more.has(MoreMutants::DISCARD_NOT_FROZEN)"))
add("freeze", "whether the cut opens as itself is not stored: no held cut says it does", "self.store(base + 3, u64::from(itself));", "")
add("freeze", "the count and the open map move in two stores, the map first",
    ("freeze", "if !self.mutants.has(Mutants::FREEZE_SPLIT) {\n", "if !self.mutants.has(Mutants::FREEZE_SPLIT) {\n            self.store(at::COUNT, (number - 1) | ((clean as u64) << OPEN_SHIFT));\n"))
add("freeze", "the count and the open map move in two stores, the count first",
    ("freeze", "if !self.mutants.has(Mutants::FREEZE_SPLIT) {\n", "if !self.mutants.has(Mutants::FREEZE_SPLIT) {\n            self.store(at::COUNT, number | ((open as u64) << OPEN_SHIFT));\n"))
add("freeze", "the cut whose flush is under way is not let go: no slot is free, and no cut is made",
    ".find(|h| h.cut.phase == Phase::Flushing)", ".find(|h| h.cut.phase == Phase::Flushing && h.entry > HELD)")
add("freeze", "that cut's unneeded copies are not freed", "self.free_unneeded(None);", "")
add("freeze", "that cut is not counted as replaced", "self.replaced += 1;", "")
add("freeze", "`lo` is the count: with no cut held it leaves out what the open map was given",
    "let lo = self.next_lo();", "let lo = self.count();")
add("freeze", "flag `REPLACED_AT_INSTANT`", "self.mutants.has(Mutants::REPLACED_AT_INSTANT)", "!self.mutants.has(Mutants::REPLACED_AT_INSTANT)")
add("flushed", "the phase is not looked at: a flush done twice moves the cut again", "cut.cut.phase != Phase::Flushing", "cut.cut.number == 0")
add("flushed", "flag `REPLACED_MAP_DROPPED`", "self.mutants.has(Mutants::REPLACED_MAP_DROPPED)", "!self.mutants.has(Mutants::REPLACED_MAP_DROPPED)")
add("flushed", "flag `REPLACED_COPIES_FREED`", ".has(Mutants::REPLACED_COPIES_FREED)\n                        .then_some", ".eq(&self.mutants)\n                        .then_some")
add("flushed", "the newer cut's phase is stored before it takes the map",
    ("flushed", "if self.mutants.has(Mutants::REPLACED_MAP_DROPPED) {", "self.set_phase(number, Phase::Waiting);\n                if self.mutants.has(Mutants::REPLACED_MAP_DROPPED) {"))
add("flushed", "the newer cut's phase stays \"flushing\"", "self.set_phase(number, Phase::Waiting);", "")
add("flushed", "the replaced cut's unneeded copies are not freed",
    "self.free_unneeded(\n                    self.mutants\n                        .has(Mutants::REPLACED_COPIES_FREED)\n                        .then_some(waiting.cut.number),\n                );", "")
add("flushed", "the replaced cut is not counted", "self.replaced += 1;", "")
add("flushed", "with none waiting the cut is always the one being uploaded: two are",
    "None if !uploading => self.set_phase(number, Phase::Uploading)", "None if !uploading || uploading => self.set_phase(number, Phase::Uploading)")
add("flushed", "with nothing being uploaded the cut only waits", "None if !uploading => self.set_phase(number, Phase::Uploading)", "None if !uploading => self.set_phase(number, Phase::Waiting)")
add("flush_failed", "the map always goes to the open map, past a newer cut",
    ".find(|c| c.number > number)", ".find(|c| c.number > number && c.number == 0)")
add("flush_failed", "the map is dropped with the cut", "self.give(cut, heir);", "let _ = heir; self.drop_map(cut);")
add("flush_failed", "the unneeded copies are not freed", "self.free_unneeded(None);", "")
# ---------------------------------------------------------------- release
sec("g")
add("release", "a cut that is not the one being uploaded can be released", "h.cut.number == number && h.cut.phase == Phase::Uploading", "h.cut.number == number")
add("release", "the open map's `lo` is not stored when the last cut goes", "self.store(at::OPEN_LO, number);", "")
add("release", "the open map's `lo` is stored after the cut has gone",
    "if holds.len() == 1 {\n            self.store(at::OPEN_LO, number);\n        }\n        self.drop_cut(number);", "self.drop_cut(number);\n        if holds.len() == 1 {\n            self.store(at::OPEN_LO, number);\n        }")
add("release", "the open map's `lo` becomes the count, not the cut's number", "self.store(at::OPEN_LO, number);", "let count = self.count(); self.store(at::OPEN_LO, count);")
add("release", "the cut's map is let go while the cut still names it (so it is not cleared)",
    "self.drop_cut(number);\n        self.let_go(cut.parts.first);", "self.let_go(cut.parts.first);\n        self.drop_cut(number);")
add("release", "the cut's map is cleared before the cut goes",
    "self.drop_cut(number);", "self.maps.clear(&mut self.region, cut.parts.first);\n        self.drop_cut(number);")
add("release", "the released cut gives its map to the next one",
    "self.drop_cut(number);\n        self.let_go(cut.parts.first);", "match holds.get(1) { Some(next) => self.give(cut, Heir::Cut(next.cut.number)), None => self.drop_map(cut) }")
add("release", "the cut that waits is not the next to be uploaded", "self.set_phase(waiting.cut.number, Phase::Uploading);", "let _ = waiting;")
add("release", "the next cut is being uploaded though its flush is under way",
    "holds.iter().find(|h| h.cut.phase == Phase::Waiting)", "holds.get(1)")
add("release", "the cut that waits is made the next before the released one goes",
    ("release", "self.drop_cut(number);", "for h in &holds { if h.cut.phase == Phase::Waiting { self.set_phase(h.cut.number, Phase::Uploading); } }\n        self.drop_cut(number);"))
add("release", "the unneeded copies are not freed", "self.free_unneeded(None);", "")
add("release", "the hole set is not dropped", "self.drop_unneeded_holes();", "")
# ---------------------------------------------------------------- abandon
sec("h")
add("abandon_uploading", "a cut that is not being uploaded is abandoned too", " && cut.phase == Phase::Uploading", "")
add("abandon_uploading", "whatever number is asked, the cut being uploaded goes", "cut.number == number && ", "")
add("abandon", "the newest cut goes, not the oldest", "holds.first().copied()?", "holds.last().copied()?")
add("abandon", "flag `ABANDONED_TO_FLUSHING`", "if self.mutants.has(Mutants::ABANDONED_TO_FLUSHING)", "if !self.mutants.has(Mutants::ABANDONED_TO_FLUSHING)")
add("abandon", "flag `ABANDONED_TO_OPEN`", "if self.mutants.has(Mutants::ABANDONED_TO_OPEN)", "if !self.mutants.has(Mutants::ABANDONED_TO_OPEN)")
add("abandon", "flag `ABANDONED_MAP_DROPPED`", "if self.mutants.has(Mutants::ABANDONED_MAP_DROPPED)", "if !self.mutants.has(Mutants::ABANDONED_MAP_DROPPED)")
add("all_of", "flag `ABANDONED_COPIES_FREED`", ".has(Mutants::ABANDONED_COPIES_FREED)", ".eq(&self.mutants)")
add("abandon", "an oldest cut not being uploaded gives its map to the open map, past a newer cut", ".get(1)", ".get(HELD)")
add("abandon", "the cut that waits is not the next to be uploaded", "self.set_phase(waiting.cut.number, Phase::Uploading);", "let _ = waiting;")
add("abandon", "the cut is counted before it goes",
    ("abandon", "if self.mutants.has(Mutants::ABANDONED_MAP_DROPPED) {", "self.store(at::ABANDONED, abandoned + 1);\n        if self.mutants.has(Mutants::ABANDONED_MAP_DROPPED) {"))
add("abandon", "the cut is not counted (its entry stays in the word)", "self.store(at::ABANDONED, abandoned + 1);", "let _ = abandoned;")
add("begin_abandoning", "the entry is not stored: a death in the abandoning counts nothing",
    "self.store(\n            at::ABANDONED,\n            abandoned | ((held.entry as u64 + 1) << ABANDONING_SHIFT),\n        );", "let _ = held;")
add("begin_abandoning", "the entry is stored without the plus one: slot 0 is no entry, slot 1 names slot 0",
    "(held.entry as u64 + 1)", "(held.entry as u64)")
add("abandon", "the unneeded copies are not freed", "self.free_unneeded(self.all_of(oldest.cut.number));", "")
add("abandon_all_with", "only one cut goes", "for _ in 0..HELD {", "for _ in 0..1 {")
add("abandon_all_with", "the open epoch is marked whole first", "let mut abandoned = Vec::new();", "let mut abandoned = Vec::new(); let epoch = self.epoch(); self.store(at::WHOLE, epoch);")
add("abandon_all_with", "the open epoch is not marked whole", "self.store(at::WHOLE, self.epoch());", "")
add("abandon_all_with", "the newest cut's epoch is marked, not the open one", "self.store(at::WHOLE, self.epoch());", "self.store(at::WHOLE, self.count());")
add("abandon_all_with", "the open map is cleared before the epoch is marked", "self.store(at::WHOLE, self.epoch());", "if present.is_empty() { self.maps.clear(&mut self.region, open); }\n            self.store(at::WHOLE, self.epoch());")
add("abandon_all_with", "the hole set is dropped", "self.store(at::WHOLE, self.epoch());", "self.store(at::WHOLE, self.epoch());\n            if let Some(base) = self.holes_base { if self.holes() == Holes::Held { self.store(base, Holes::Dropped.code()); } }")
add("abandon_all_with", "flag `REWIND_KEEPS_D`", "!self.more.has(MoreMutants::REWIND_KEEPS_D)", "self.more.has(MoreMutants::REWIND_KEEPS_D)")
add("abandon_all_with", "the present blocks are not put in the open map", "self.maps.insert_range(&mut self.region, open, first, count);", "let _ = (open, first, count);")
add("abandon_all_with", "the present blocks are put in the open map after the epoch is marked",
    "for &(first, count) in present {\n                self.maps.insert_range(&mut self.region, open, first, count);\n            }\n            self.store(at::WHOLE, self.epoch());",
    "self.store(at::WHOLE, self.epoch());\n            for &(first, count) in present {\n                self.maps.insert_range(&mut self.region, open, first, count);\n            }")
add("abandon_all_with", "only the first range of the present blocks is taken", "in present {", "in present.iter().take(1) {")
# ---------------------------------------------------------------- settle
sec("i")
add("settle", "a cut recorded and not counted stays in its slot", "if self.load(base) > count {", "if self.load(base) == u64::MAX && count > 0 {")
add("settle", "the newest cut's state is not made good after a death between the count and it", "self.put_newest(&newest.state, newest.itself);", "")
add("settle", "the newest *held* cut is recorded as the newest, whatever the count", "newest.number == count && ", "")
add("settle", "only the state is compared: a wrong \"opens as itself\" stays", "self.newest_cut() != Some((newest.state, newest.itself))", "self.newest() != Some(newest.state)")
add("settle", "a taking by the open map is not finished", "if open.also == Some(donor.parts.first) {", "if open.also == Some(MAPS + donor.parts.first) {")
add("settle", "a taking by a cut is not finished", ".find(|heir| heir.parts.also == Some(donor.parts.first))", ".find(|heir| heir.parts.also == Some(MAPS + donor.parts.first))")
add("settle", "the cut under abandoning is counted though it is still held", "self.abandoned() + u64::from(gone)", "self.abandoned() + 1 + u64::from(gone && !gone)")
add("settle", "the cut under abandoning is never counted", "self.abandoned() + u64::from(gone)", "self.abandoned() + u64::from(gone && !gone)")
add("settle", "the entry stays in the word once its cut is counted", "self.abandoned() + u64::from(gone)", "self.load(at::ABANDONED) + u64::from(gone)")
add("settle", "the abandoning is judged before the takings are finished",
    ("settle", "loop {\n            let holds = self.holds();", "let entry = (self.load(at::ABANDONED) >> ABANDONING_SHIFT) as usize;\n        if entry != 0 {\n            let gone = self.held_at(entry - 1).is_none();\n            self.store(at::ABANDONED, self.abandoned() + u64::from(gone));\n        }\n        loop {\n            let holds = self.holds();"))
add("settle", "a cut's unfinished move is left", "self.finish(Heir::Cut(held.cut.number));", "let _ = held;")
add("settle", "the open map's unfinished move is left", "self.finish(Heir::Open);", "")
add("settle", "a flush under way is not taken as done by the start's sync", "self.flushed(cut.number);", "")
add("settle", "a cut whose flush was under way is let go, not kept", "self.flushed(cut.number);", "self.flush_failed(cut.number);")
add("settle", "two waiting cuts stay two", "self.give(*older, Heir::Cut(newest.cut.number));", "let _ = (older, newest);")
add("settle", "no cut is made the one being uploaded", "self.set_phase(oldest.number, Phase::Uploading);", "let _ = oldest;")
add("settle", "a mark the newest cut has taken is not cleared", "if self.mark() == self.newest() {", "if self.mark() == self.newest() && self.mark().is_none() {")
add("settle", "every mark is cleared", "if self.mark() == self.newest() {", "if self.mark().is_some() {")
add("settle", "maps that nothing names are not cleared", "self.let_go(map);", "let _ = map;")
add("settle", "the unneeded records are not freed", "self.free_unneeded(None);", "")
add("settle", "the hole set is not dropped", "self.drop_unneeded_holes();", "")
# ---------------------------------------------------------------- records
sec("j")
add("needed", "a record made in the epoch after `lo` is not needed (`lo < number`)", "record.lo <= h.cut.number", "record.lo < h.cut.number")
add("needed", "a record is needed by the cut of its `hi` too", "h.cut.number < record.hi", "h.cut.number <= record.hi")
add("needed", "every record of a held cut's epochs is needed, in its map or not", "&& self.reads_content(h, record.block)", "")
add("needed", "a whole cut's need of a block outside its map is not counted",
    "self.reads_content(h, record.block)", "self.in_parts(h.parts, record.block)")
add("free_record", "the record is freed in memory only", "self.store_record(base, 0);", "let _ = base;")
add("free_record", "the slot is not free again", "self.free_records.push(index);", "")
add("free_record", "every record of the block leaves the index", "list.retain(|&i| i != index);", "list.clear();")
add("bound", "the bound is not held to the room for records", ".min(self.capacity as u64 * BLOCK_SIZE)", "")
add("reads_content", "a cut that counts every block reads only its map", "(self.counts_every_block(&held.cut) && !self.hole_of(&held.cut, block))", "(held.entry > HELD && !self.hole_of(&held.cut, block))")
add("reads_content", "a hole's zeros are content: a write into a hole is copied", " && !self.hole_of(&held.cut, block)", "")
add("wanted", "the oldest held cut whose map holds the block, not the newest", "holds.iter().rev().find(", "holds.iter().find(")
add("wanted", "the record's `lo` is the cut's own `lo`: one epoch too early", "newest.cut.lo + 1", "newest.cut.lo")
add("wanted", "always 0: the copy counts for every older cut too", "newest.cut.lo + 1", "0 * newest.cut.lo")
add("wanted", "a block in no held map is never copied, whole cuts or not", ".then_some(0)", ".then_some(0).filter(|_| self.blocks == 0)")
add("wanted", "with the block in no map, only the newest held cut is asked", "holds\n            .iter()\n            .any(|h| self.reads_content(h, block))", "holds\n            .iter()\n            .rev().take(1)\n            .any(|h| self.reads_content(h, block))")
# ---------------------------------------------------------------- change
sec("k")
add("change", "a range is not cut at the volume's end", ".min(self.blocks)", "")
add("change", "`wrapping_add` for `saturating_add`: a change that overflows is no change", "first.saturating_add(count)", "first.wrapping_add(count)")
add("change", "the discard bits are not cleared before the first part", "self.clear_written(first, end);", "")
add("change", "the discard bits are not cleared again once a part is recorded", "self.clear_written(run, from.min(end));", "let _ = run;")
add("change", "the records and bits are stored before the copies are made",
    "let made = plan.copy(io);\n            let run = from;\n            from = self.record_plan(plan, made)?;",
    "let run = from;\n            let twin = Plan { epoch: plan.epoch, from: plan.from, to: plan.to, copies: plan.copies.clone() };\n            from = self.record_plan(plan, Ok(()))?;\n            let _ = twin.copy(io);")
add("change", "the bits are set before the copies are made and recorded",
    "let made = plan.copy(io);", "self.set_bits(plan.from, plan.to); let made = plan.copy(io);")
add("change", "a copy that failed is taken as made", "let made = plan.copy(io);", "let made = plan.copy(io).or(Ok(()));")
add("plan", "a block already in the open map is planned again", "if self.in_parts(open, block) {", "if self.in_parts(open, block) && self.blocks == 0 {")
add("plan", "a record made for this change before a death is made again", "record.hi == plan.epoch", "record.hi > plan.epoch")
add("plan", "any record of the block, of an older epoch too, counts as made for this change", "record.hi == plan.epoch", "record.hi <= plan.epoch")
add("plan", "the bound is not looked at", "if self.copied() + BLOCK_SIZE > self.bound() {", "if self.copied() > self.bound() + self.blocks * BLOCK_SIZE {")
add("plan", "a cut goes one copy before the bound is reached",
    ("plan", "if self.copied() + BLOCK_SIZE > self.bound() {", "if self.copied() + BLOCK_SIZE >= self.bound() {"),
    ("plan", "while self.copied() + BLOCK_SIZE > self.bound() {", "while self.copied() + BLOCK_SIZE >= self.bound() {"))
add("plan", "only one cut goes at the bound, though the copies stay past it",
    "self.unplan(&mut plan, gone);", "self.unplan(&mut plan, gone); break;")
add("plan", "the copies planned for a cut that went stay in the plan", "self.unplan(&mut plan, gone);", "let _ = gone;")
add("plan", "the held cuts are not read again after the bound", "holds = self.holds();\n                open = self.open();", "open = self.open();")
add("plan", "the open map is not read again after the bound", "holds = self.holds();\n                open = self.open();", "holds = self.holds();")
add("plan", "the slots are not put in the order of the blocks", "slots.sort_unstable();", "")
add("plan", "flag `DISCARD_COPY_SKIPPED`", "self.more.has(MoreMutants::DISCARD_COPY_SKIPPED)", "!self.more.has(MoreMutants::DISCARD_COPY_SKIPPED)")
add("unplan", "a slot taken out of the plan is not free again", "self.free_records.push(copy.slot);", "let _ = copy;")
add("runs", "blocks in a row are one run whatever their slots", " && last.slot + 1 == copy.slot", "")
add("runs", "slots in a row are one run whatever their blocks", "last.block + 1 == copy.block && ", "")
add("runs", "every copy is a run of its own", "last.block + 1 == copy.block && ", "last.block == copy.block && ")
add("copy, impl Plan", "a failed run is told as made: the index after it", ("copy", ".map_err(|e| (at, e))?;", ".map_err(|e| (at + n, e))?;"))
add("copy, impl Plan", "a failed write of a copy is not told", ("copy", ".and_then(|()| io.write_copies(slot, &buf))", ".map(|()| { let _ = io.write_copies(slot, &buf); })"))
add("record_plan", "a record's block is stored before its epochs",
    "self.store_record(base + 1, copy.lo | (plan.epoch << 32));\n            self.store_record(base, copy.block + 1);",
    "self.store_record(base, copy.block + 1);\n            self.store_record(base + 1, copy.lo | (plan.epoch << 32));")
add("store_record", "flag `COPY_UNRECORDED`", "self.mutants.has(Mutants::COPY_UNRECORDED)", "!self.mutants.has(Mutants::COPY_UNRECORDED)")
add("record_plan", "a record holds the epoch after too (`hi` one more)", "plan.epoch << 32", "(plan.epoch + 1) << 32")
add("record_plan", "the bits are set before the records",
    "for copy in &plan.copies[..made] {", "if failed.is_none() { self.set_bits(plan.from, plan.to); }\n        for copy in &plan.copies[..made] {")
add("record_plan", "the copies made before a failed run are not recorded", "&plan.copies[..made]", "&plan.copies[..if failed.is_some() { 0 } else { made }]")
add("record_plan", "the slots of the copies not made are not free again", "self.free_records.push(copy.slot);", "let _ = copy;")
add("record_plan", "at a failed run the bits of the whole part are set", "self.set_bits(plan.from, block);", "self.set_bits(plan.from, plan.to);")
add("record_plan", "at a failed run the bits before it are not set", "self.set_bits(plan.from, block);", "")
add("record_plan", "the change goes on after the part, not after the failed block", "Ok(block + 1)", "Ok(plan.to)")
add("record_plan", "the failed block's bit is not set", "self.maps.insert(&mut self.region, open.first, block);", "let _ = open;")
add("record_plan", "the failed block's bit is set before the cuts that need it go",
    "let holds = self.holds();\n        self.abandon_needing(&holds, block);", "let holds = self.holds();\n        let first = self.open().first;\n        self.maps.insert(&mut self.region, first, block);\n        self.abandon_needing(&holds, block);")
add("record_plan", "the cuts that need the failed copy stay", "self.abandon_needing(&holds, block);", "let _ = &holds;")
add("record_plan", "flag `COPY_FAILURE_FAILS`", "self.mutants.has(Mutants::COPY_FAILURE_FAILS)", "!self.mutants.has(Mutants::COPY_FAILURE_FAILS)")
add("abandon_needing", "the oldest cut that holds the block, and every newer one, go", ".rposition(|h| self.in_parts(h.parts, block))", ".position(|h| self.in_parts(h.parts, block))")
add("abandon_needing", "the newer cuts stay", "holds[from..].iter().rev()", "holds[from..=from].iter().rev()")
add("abandon_needing", "every held cut goes", "holds[from..].iter().rev()", "holds[from.min(0)..].iter().rev()")
add("abandon_needing", "the cuts go oldest first", "holds[from..].iter().rev()", "holds[from..].iter()")
add("abandon_needing", "a cut that counts every block and reads the block in no map stays",
    ".or_else(|| holds.iter().rposition(|h| self.reads_content(h, block)))", "")
add("abandon_needing", "the cuts are not counted", "self.store(at::ABANDONED, abandoned + 1);", "self.store(at::ABANDONED, abandoned);")
add("abandon_needing", "each cut is counted before it goes", "self.give(*held, Heir::Open);\n            self.store(at::ABANDONED, abandoned + 1);", "self.store(at::ABANDONED, abandoned + 1);\n            self.give(*held, Heir::Open);")
add("abandon_needing", "the unneeded copies are not freed", "self.free_unneeded(None);", "")
# ---------------------------------------------------------------- reading
sec("l")
add("read", "a discarded block reads its content", "self.discarded_in(cut.parts, block)", "self.blocks == 0 && self.discarded_in(cut.parts, block)")
add("read", "a block a newer cut or the open map discarded reads as zeros too", "self.discarded_in(cut.parts, block)", "self.discarded_in(cut.parts, block) || self.discarded_in(self.open(), block)")
add("read", "a block outside the map of a cut that is not whole reads as the image", "return Some(Read::Unchanged);", "return Some(Read::Image);")
add("read", "the hole set is not read: a hole's block reads as the image", "return Some(Read::Zero);\n            }\n        }", "}\n        }")
add("read", "a change in the open epoch is not seen", "self.in_parts(self.open(), block)\n            ||", "")
add("read", "a change in a newer held cut's epochs is not seen", "holds[at + 1..]", "holds[holds.len()..]")
add("read", "the cut's own changes count as made after it", "holds[at + 1..]", "holds[at..]")
add("read", "a record whose `hi` is the cut's number is read", "number < record.hi", "number <= record.hi")
add("read", "a record of a later `lo` is read", "record.lo <= number && ", "")
add("read", "a block with no record reads as unchanged, not as the image (mid-taking)", ".map_or(Read::Image,", ".map_or(Read::Unchanged,")
add("in_hole", "a dropped hole set is still read", "self.holes() != Holes::Held", "self.holes() == Holes::None")
add("hole_of", "a cut whose `lo` is not 0 reads holes as zeros", "cut.lo == 0 && ", "")
add("hole_of", "both: a dropped set is read, by a cut whose `lo` is not 0",
    ("in_hole", "self.holes() != Holes::Held", "self.holes() == Holes::None"), ("hole_of", "cut.lo == 0 && ", ""))
add("drop_unneeded_holes", "dropped while a held cut with `lo` 0 reads by it", "holds.iter().any(|h| h.cut.lo == 0)\n            || ", "")
add("drop_unneeded_holes", "dropped while the next cut's `lo` is 0", "\n            || (holds.is_empty() && self.load(at::OPEN_LO) == 0)", "")
add("hole_run_end", "the run goes on past `stop` to its chunk's end", ".min(stop)\n", ".min(self.blocks)\n")
add("hole_run_end", "the bits before the block's chunk count too", "(word >> (chunk % 64)).trailing_ones()", "word.trailing_ones()")
add("zero_run_end", "the map's next block does not end the run", ".unwrap_or(stretch)", ".unwrap_or(stretch).max(stretch)")
add("zero_run_end", "a run ends where the look does, every 4096 blocks", "if end < stretch || stretch >= self.blocks {", "if end <= stretch {")
add("map_from", "the second part's blocks are left out", "std::iter::once(cut.parts.first)\n            .chain(cut.parts.also)\n            .collect()", "std::iter::once(cut.parts.first).collect()")
add("map_from", "the discarded blocks are left out", "Some(self.with_discarded(&maps, changed, from, limit))", "Some(changed)")
add("map_from", "a whole cut lists only the blocks changed", "if self.counts_every_block(&cut.cut) {", "if self.counts_every_block(&cut.cut) && self.blocks == 0 {")
add("map_from", "of a whole cut the last block is left out", "min(self.blocks);\n            return Some(((from..end)", "min(self.blocks - 1);\n            return Some(((from..end)")
add("slice_from", "a discarded block is named to be read, where the cut reads no holes", "if !self.take_discarded(&cut, block, &mut slice) {", "if self.blocks > 0 || !self.take_discarded(&cut, block, &mut slice) {")
add("slice_from", "a discarded block is named to be read, where the cut reads holes", "if self.take_discarded(&cut, block, &mut slice) {\n                block += 1;", "if self.blocks == 0 && self.take_discarded(&cut, block, &mut slice) {\n                block += 1;")
add("slice_from", "a block written into a hole before the instant is named as zeros", " || self.in_parts(cut.parts, block)", "")
add("slice_from", "the runs of zeros in a slice are not bounded", "\n            && slice.zeroes.len() < SLICE_ZERO_RUNS", "")
add("slice_from", "the slice after one that ends at the limit leaves a block out", "slice.next = (block < self.blocks).then_some(block);", "slice.next = (block + 1 < self.blocks).then_some(block + 1);")
add("changed_after", "a cut whose own epoch is the whole one says `None` (`>=`)", "self.whole() > number", "self.whole() >= number")
add("changed_after", "a later whole mark is not seen: the answer is the maps' words", "self.whole() > number", "self.whole() == u64::MAX")
add("changed_after", "the open map is left out", "std::iter::once(self.open()).chain(\n            self.holds()\n                .into_iter()\n                .filter(|h| h.cut.number > number)\n                .map(|h| h.parts),\n        )",
    "self.holds().into_iter().filter(|h| h.cut.number > number).map(|h| h.parts)")
add("changed_after", "the newer held cuts are left out", ".filter(|h| h.cut.number > number)", ".filter(|h| h.cut.number > number && h.entry > HELD)")
add("changed_after", "second parts are left out", "maps.extend(parts.also);", "")
# ---------------------------------------------------------------- discards
sec("m")
d("notes_discards", "flag `DISCARD_ON_CACHE`: a `cache` volume notes discards", "!self.present_only || ", "!self.present_only || self.present_only || ")
d("discard", "a discard sets the changed bit too: the next write makes no copy", "end - first\n    }", "{ let (maps, n) = (self.maps, end - first); maps.insert_range(&mut self.region, open, first, n); n }\n    }")
d("discard", "a range is not cut at the volume's end", ".min(self.blocks)", "")
d("discard", "a discard is noted in the newest held cut's map, if one is held", "let open = self.open().first;", "let open = self.holds().last().map_or(self.open().first, |h| h.parts.first);")
d("discard", "a discard clears the range's bits (a second discard undoes the first)", "dmaps.insert_range(self.plane(), open, first, end - first);", "if (first..end).all(|b| self.discarded_in(self.open(), b)) { dmaps.remove_range(self.plane(), open, first, end - first); } else { dmaps.insert_range(self.plane(), open, first, end - first); }")
d("clear_written", "flag `DISCARD_KEEPS_ON_WRITE`", "self.more.has(MoreMutants::DISCARD_KEEPS_ON_WRITE)", "!self.more.has(MoreMutants::DISCARD_KEEPS_ON_WRITE)")
d("clear_written", "only the open map's first part is cleared", ".chain(open.also)", "")
d("clear_written", "every map's bits are cleared, the held cuts' too", "std::iter::once(open.first).chain(open.also)", "0..MAPS + 0 * open.first")
d("clear_written", "the last block of a write keeps its bit", "remove_range(plane, map, first, end - first)", "remove_range(plane, map, first, end - first - 1)")
d("discarded_in", "the second part is not looked at", ".chain(parts.also)", "")
d("take_discards", "flag `GIVE_NO_MASK`", "!self.more.has(MoreMutants::GIVE_NO_MASK)", "self.more.has(MoreMutants::GIVE_NO_MASK)")
d("take_discards", "the donor's bits are masked by the donor's own changed blocks", "maps.word(&self.region, first, word)", "maps.word(&self.region, also, word)")
d("take_discards", "the roles go by size: the smaller part's bits are masked by the larger's changed blocks",
    ("take_discards", "let words = self.discard_words(also);", "let (first, also) = (large, small); let words = self.discard_words(also);"))
d("take_discards", "the heir's bits are masked by the donor's changed blocks too",
    ("take_discards", "self.move_discards(small, large);", "let words = self.discard_words(first); for word in words { let changed = self.maps.word(&self.region, also, word); let dmaps = self.dmaps; if let Some(plane) = &mut self.discards { let bits = dmaps.word(plane, first, word); dmaps.put_word(plane, first, word, bits & !changed); } }\n        self.move_discards(small, large);"))
d("discard_words", "flag `D_BY_C_SUMMARY`", "self.more.has(MoreMutants::D_BY_C_SUMMARY)", "!self.more.has(MoreMutants::D_BY_C_SUMMARY)")
d("let_go_discards", "flag `D_NOT_CLEARED_AT_LET_GO`", "|| self.more.has(MoreMutants::D_NOT_CLEARED_AT_LET_GO)", "|| !self.more.has(MoreMutants::D_NOT_CLEARED_AT_LET_GO)")
add("freeze", "flag `DISCARD_NOT_FROZEN`", "self.more.has(MoreMutants::DISCARD_NOT_FROZEN)", "!self.more.has(MoreMutants::DISCARD_NOT_FROZEN)")
d("clear_discards", "only the open map's bits go", "self.discards = None;", "let open = self.open().first; let words = self.discard_words(open); let dmaps = self.dmaps; if let Some(plane) = &mut self.discards { dmaps.clear_words(plane, open, &words); }")
d("with_discarded", "a block both changed and discarded is listed twice", "all.dedup();", "")
d("with_discarded", "the list is not in order", "all.sort_unstable();", "")
d("with_discarded", "the next block is the changed blocks' alone", "for after in [cnext, dnext].into_iter().flatten() {", "for after in [cnext, dnext].into_iter().take(1).flatten() {")
d("with_discarded", "more than `limit` blocks are given", "all.truncate(limit);", "")
d("take_discarded", "a discard over a block not changed counts as a read saved", "if self.in_parts(cut.parts, block) || self.counts_every_block(&cut.cut) {", "if block < self.blocks {")
d("take_discarded", "a run is one block longer than it is at each join", "*count += 1", "*count += 2")
d("take_discarded", "blocks not in a row are one run", "if *first + *count == block =>", "if *first + *count <= block =>")

# ---------------------------------------------------------------- added after the first run
sec("a")
add("open, impl Taken", "a named state of version 2 is made again at this version's length", ("open", "len == old_words as u64 * 8 => old_words", "len == old_words as u64 * 8 => words"))
add("open, impl Taken", "a region in memory of another length counts as kept", ("open", "MemRegion::new(words)), false)", "MemRegion::new(words)), true)"))
add("open, impl Taken", "with no start token found, the one this open writes is looked for", ("open", "start: found.unwrap_or_default()", "start: found.unwrap_or(start)"))
sec("l")
add("zero_run_end", "each look into the hole set begins at the run's first block (cost)", "self.hole_run_end(from, stop)", "self.hole_run_end(block, stop)")
add("zero_run_end", "each look into the map begins at the run's first block (cost)", "maps, from, stretch)", "maps, block, stretch)")
add("zero_run_end", "each look into the map goes to the volume's end (cost)", "maps, from, stretch)\n                .unwrap_or(stretch)", "maps, from, self.blocks)\n                .unwrap_or(stretch).min(stretch)")
add("hole_run_end", "the look goes to the hole's end, past `stop` (cost)", "stop.div_ceil(HOLE_BLOCKS).min(chunks)", "chunks")
add("slice_from", "a limit of 0 gives an empty slice that goes on from itself", "let limit = limit.max(1);", "")
add("slice_from", "the limit on the blocks is not looked at, where the cut reads holes", "&& slice.blocks.len() < limit", "&& slice.blocks.len() < limit.max(usize::MAX)")
add("map", "the second part's blocks are left out", "std::iter::once(cut.parts.first)\n            .chain(cut.parts.also)\n            .collect()", "std::iter::once(cut.parts.first).collect()")
sec("k")
add("change", "a change of any length is planned as one part", "from.saturating_add(RUN_BLOCKS)", "from.saturating_add(count)")
sec("m")
d("discarded", "the second part's blocks are left out", ".chain(cut.parts.also)", "")
d("discard", "the first discard makes a plane, a later one makes it anew", "let dmaps = self.dmaps;", "let dmaps = self.dmaps; if end - first > 64 { self.discards = None; }")
sec("e")
add("weight's use, `finish`", "the first part is always the larger (cost)", ("finish", "<= self.maps.weight(&self.region, parts.first)", "<= u64::MAX"))

# ---------------------------------------------------------------- the promotion, code as at 68ec2671
sec("n")
add('whole_held', 'the open epoch is not looked at',
    ('whole_held', '.or(held.last().filter(|_| open))\n            ', ''), file=S)
add('whole_held', 'with only the open epoch whole, the oldest held cut is named',
    ('whole_held', 'held.last()', 'held.first()'), file=S)
add('whole_held', 'a held cut is named though nothing is whole',
    ('whole_held', '.filter(|_| open)', ''), file=S)
add('whole_held', 'asks `counts_every_block`: no cut of a `cache` volume is found',
    ('whole_held', 'self.is_whole(cut)', 'self.counts_every_block(cut)'), file=S)
add('whole_held', 'only the newest held cut is looked at',
    ('whole_held', 'held.iter()\n            .find(', 'held.iter()\n            .rev()\n            .take(1)\n            .find('), file=S)
add('whole_held', 'only the oldest held cut is looked at',
    ('whole_held', 'held.iter()\n            .find(', 'held.iter()\n            .take(1)\n            .find('), file=S)
add('whole_held', 'only the cut being uploaded is looked at',
    ('whole_held', 'self.is_whole(cut)', 'cut.phase == Phase::Uploading && self.is_whole(cut)'), file=S)
add('whole_held', 'a cut whose flush is under way is passed over',
    ('whole_held', 'self.is_whole(cut)', 'cut.phase != Phase::Flushing && self.is_whole(cut)'), file=S)
add('whole_held', 'only a cut of `lo` 0 is found (the first cut of the state)',
    ('whole_held', 'self.is_whole(cut)', 'cut.lo == 0 && self.is_whole(cut)'), file=S)
add('whole_held', "only a cut of the very epoch marked is found, not one that took such a cut's map",
    ('whole_held', 'self.is_whole(cut)', 'cut.number == self.whole()'), file=S)
add('whole_held', 'every cut of `lo` 0 is found, whether marked or not',
    ('whole_held', 'self.is_whole(cut)', 'cut.lo == 0 || self.is_whole(cut)'), file=S)
add('whole_held', "the cut's `lo` is given, not its number",
    ('whole_held', '|cut| cut.number', '|cut| cut.lo'), file=S)
add('hold_every_block_if_whole', 'not asked whether a cut is held',
    ('hold_every_block_if_whole', 'self.held().is_empty() && ', ''), file=S)
add('hold_every_block_if_whole', 'only a cut being uploaded counts as held',
    ('hold_every_block_if_whole', 'self.held().is_empty()', '!self.held().iter().any(|c| c.phase == Phase::Uploading)'), file=S)
add('hold_every_block_if_whole', 'not asked whether the open epoch is whole',
    ('hold_every_block_if_whole', ' && self.whole() > self.next_lo()', ''), file=S)
add('hold_every_block_if_whole', '`whole >= lo`: also after the whole cut is uploaded',
    ('hold_every_block_if_whole', 'self.whole() > self.next_lo()', 'self.whole() >= self.next_lo()'), file=S)
add('hold_every_block_if_whole', 'only where the mark is of the open epoch itself, not of a whole cut let go into it',
    ('hold_every_block_if_whole', 'self.whole() > self.next_lo()', 'self.whole() == self.epoch()'), file=S)
add('hold_every_block_if_whole', "only in a state's first epochs (`lo` 0), not after a mismatch",
    ('hold_every_block_if_whole', 'self.whole() > self.next_lo()', 'self.whole() > 0 && self.next_lo() == 0'), file=S)
add('hold_every_block_if_whole', "never on a `cache` volume's state",
    ('hold_every_block_if_whole', 'if self.held()', 'if !self.present_only && self.held()'), file=S)
add('hold_every_block_if_whole', 'the first block is left out',
    ('hold_every_block_if_whole', 'open, 0, self.blocks)', 'open, 1, self.blocks - 1)'), file=S)
add('hold_every_block_if_whole', 'the last block is left out',
    ('hold_every_block_if_whole', 'open, 0, self.blocks)', 'open, 0, self.blocks - 1)'), file=S)
add('hold_every_block_if_whole', 'the second half of the blocks is left out',
    ('hold_every_block_if_whole', 'open, 0, self.blocks)', 'open, 0, self.blocks / 2)'), file=S)
add('hold_every_block_if_whole', 'the blocks go to map 0, whichever the open map is',
    ('hold_every_block_if_whole', 'let open = self.open().first;', 'let open = 0;'), file=S)
add('hold_every_block_if_whole', 'the blocks go to a map nothing names',
    ('hold_every_block_if_whole', 'let open = self.open().first;', 'let open = self.free_map().unwrap_or(0);'), file=S)
add('hold_every_block_if_whole', 'the whole mark is cleared once the map is filled',
    ('hold_every_block_if_whole', 'open, 0, self.blocks);\n', 'open, 0, self.blocks);\n            self.store(at::WHOLE, 0);\n'), file=S)
add('hold_every_block_if_whole', 'the whole mark is cleared before the map is filled',
    ('hold_every_block_if_whole', 'let open = self.open().first;', 'let open = self.open().first; self.store(at::WHOLE, 0);'), file=S)
add('hold_every_block_if_whole', "the open map's `lo` moves to the count",
    ('hold_every_block_if_whole', 'let open = self.open().first;', 'let open = self.open().first; let count = self.count(); self.store(at::OPEN_LO, count);'), file=S)
add('hold_every_block_if_whole', "the state's cuts are held to count every block from here on (`present_only` cleared)",
    ('hold_every_block_if_whole', 'let open = self.open().first;', 'let open = self.open().first; self.present_only = false;'), file=S)
add('whole_cuts_vouched', 'a state of version 2 is vouched for',
    ('whole_cuts_vouched', '.is_some_and(', '.is_none_or('), file=S)
add('whole_cuts_vouched', 'always',
    ('whole_cuts_vouched', 'self.holes_base.is_some_and(|base| self.load(base) != 0)', 'true'), file=S)
add('whole_cuts_vouched', 'never',
    ('whole_cuts_vouched', 'self.holes_base.is_some_and(|base| self.load(base) != 0)', 'false'), file=S)
add('whole_cuts_vouched', 'only by the new value: a state with a hole set is not',
    ('whole_cuts_vouched', 'self.load(base) != 0', 'self.load(base) == NO_HOLES_VOUCHED'), file=S)
add('whole_cuts_vouched', 'a dropped hole set does not vouch',
    ('whole_cuts_vouched', 'self.load(base) != 0', 'self.load(base) & 1 == 1'), file=S)
add('whole_cuts_vouched', 'only by a hole set, held or dropped',
    ('whole_cuts_vouched', 'self.load(base) != 0', 'self.holes() != Holes::None'), file=S)
add('whole_cuts_vouched', 'the word beside it is read (the chunks the set named)',
    ('whole_cuts_vouched', 'self.load(base) != 0', 'self.load(base + 1) != 0'), file=S)
add('vouch_whole_cuts', 'not stored when told true',
    ('vouch_whole_cuts', '(true, 0) => self.store(base, NO_HOLES_VOUCHED)', '(true, 0) => {}'), file=S)
add('vouch_whole_cuts', 'never withdrawn',
    ('vouch_whole_cuts', '(false, NO_HOLES_VOUCHED) => self.store(base, 0)', '(false, NO_HOLES_VOUCHED) => {}'), file=S)
add('vouch_whole_cuts', 'stored over a hole set that holds',
    ('vouch_whole_cuts', '(true, 0) =>', '(true, word) if word != NO_HOLES_VOUCHED =>'), file=S)
add('vouch_whole_cuts', 'withdrawn whatever the word is, a hole set with it',
    ('vouch_whole_cuts', '(false, NO_HOLES_VOUCHED) =>', '(false, word) if word != 0 =>'), file=S)
add('vouch_whole_cuts', 'stored as a dropped hole set',
    ('vouch_whole_cuts', 'NO_HOLES_VOUCHED),', 'Holes::Dropped.code()),'), file=S)
add('vouch_whole_cuts', 'stored as a hole set that holds',
    ('vouch_whole_cuts', 'NO_HOLES_VOUCHED),', 'Holes::Held.code()),'), file=S)
add('vouch_whole_cuts', 'kept in memory, not in the region',
    ('vouch_whole_cuts', '(true, 0) => self.store(base, NO_HOLES_VOUCHED)', '(true, 0) => { self.volatile.insert(base, NO_HOLES_VOUCHED); }'), file=S)
add('vouch_whole_cuts', 'stored in the word beside it as well',
    ('vouch_whole_cuts', 'NO_HOLES_VOUCHED),\n            (false', 'NO_HOLES_VOUCHED).max(self.store(base + 1, NO_HOLES_VOUCHED)),\n            (false'), file=S)
add('vouch_whole_cuts', 'a state of version 2 is told in the word past its records',
    ('vouch_whole_cuts', 'let Some(base) = self.holes_base else {\n            return;\n        };', 'let base = self.holes_base.unwrap_or(self.records_base + (self.capacity - 1) * RECORD_WORDS);'), file=S)
add('vouch_whole_cuts', 'stored at every call',
    ('vouch_whole_cuts', '(true, 0) =>', '(true, 0 | NO_HOLES_VOUCHED) =>'), file=S)
add('drop_unneeded_holes', 'a state with no set is marked as if one was dropped, which vouches',
    ('drop_unneeded_holes', 'self.holes() != Holes::Held', 'self.holes() == Holes::Dropped'), file=S)
sec("o")
add('promote_when_synced', 'the wait is not asked for (flag `PROMOTES_OVER_WHOLE_CUT`)',
    ('promote_when_synced', 'if self.waits_for_a_whole_cut() {', 'if self.waits_for_a_whole_cut() && false {'), file=H)
add('promote_when_synced', 'the open map is not filled (flag `OPEN_WHOLE_LEFT`)',
    ('promote_when_synced', 'state.hold_every_block_if_whole();', ''), file=H)
add('promote_when_synced', 'the state is not vouched for (flag `UNVOUCHED`)',
    ('promote_when_synced', 'state.vouch_whole_cuts(true);', ''), file=H)
add('promote_when_synced', 'the state is vouched for before the wait',
    ('promote_when_synced', 'if self.waits_for_a_whole_cut() {', 'if let Some(state) = &mut self.state { state.vouch_whole_cuts(true); }\n        if self.waits_for_a_whole_cut() {'), file=H)
add('waits_for_a_whole_cut', 'the wait ends once it was said',
    ('waits_for_a_whole_cut', 'if !self.hydrate.wait_said {', 'if self.hydrate.wait_said { return false; }\n        if !self.hydrate.wait_said {'), file=H)
add('waits_for_a_whole_cut', 'the line is said at every turn',
    ('waits_for_a_whole_cut', 'self.hydrate.wait_said = true;', ''), file=H)
add('take_up_cut_state', 'the start vouches before it looks',
    ('take_up_cut_state', 'self.let_go_unvouched(&mut cut_state);', 'cut_state.vouch_whole_cuts(true); self.let_go_unvouched(&mut cut_state);'), file=I)
add('take_up_cut_state', 'the start does not look',
    ('take_up_cut_state', 'self.let_go_unvouched(&mut cut_state);', ''), file=I)
add('take_up_cut_state', 'the start looks on a `cache` volume too',
    ('take_up_cut_state', 'if self.cache.is_none() {\n                    self.let_go', '{\n                    self.let_go'), file=I)
add('take_up_cut_state', 'the start looks only on a device it took over',
    ('take_up_cut_state', 'if self.cache.is_none() {\n                    self.let_go', 'if self.cache.is_none() && taken_over {\n                    self.let_go'), file=I)
add('take_up_cut_state', 'the start looks only on a device it created',
    ('take_up_cut_state', 'if self.cache.is_none() {\n                    self.let_go', 'if self.cache.is_none() && !taken_over {\n                    self.let_go'), file=I)
add('take_up_cut_state', "the start vouches for a `cache` volume's state too",
    ('take_up_cut_state', 'cut_state.vouch_whole_cuts(self.cache.is_none());', 'cut_state.vouch_whole_cuts(true);'), file=I)
add('take_up_cut_state', 'the start does not vouch',
    ('take_up_cut_state', 'cut_state.vouch_whole_cuts(self.cache.is_none());', ''), file=I)
add('take_up_cut_state', 'the start withdraws nothing on a `cache` volume',
    ('take_up_cut_state', 'cut_state.vouch_whole_cuts(self.cache.is_none());', 'if self.cache.is_none() { cut_state.vouch_whole_cuts(true); }'), file=I)
add('let_go_unvouched', 'only the oldest cut goes, its map to the next',
    ('let_go_unvouched', 'let gone = state.abandon_all();', 'let gone: Vec<u64> = state.held().first().map(|c| c.number).filter(|&n| state.abandon_uploading(n)).into_iter().collect();'), file=I)

SECTIONS = {
 "a": "The layout and its sizes", "b": "Beginning a state", "c": "Checking and taking up a state",
 "d": "Epochs, the whole mark, the mark and the newest cut", "e": "Held cuts, maps and takings",
 "f": "Freeze and flush", "g": "Release", "h": "Abandoning", "i": "Settling after a death", "j": "Records of copies",
 "k": "A change", "l": "Reading a held cut", "m": "Discards, `state/discard.rs`", "n": "The promotion's functions",
 "o": "Their callers, `hydrate.rs` and `inplace.rs`",
}

def plant(files, x):
    ident, _, file, label, edits, _ = x
    text = files[file]
    for fn, old, new in edits:
        pat = r"^mod at \{" if fn == "mod at" else r"\bfn " + re.escape(fn) + r"\b"
        found = [m.start() for m in re.finditer(pat, text, re.M)]
        assert found, f"{ident}: no {fn}"
        done = False
        olds = [old]
        if fn == "hold_every_block_if_whole":
            # Since skyzfs#407 the question is asked through a helper.
            olds.append(old.replace("self.whole() > self.next_lo()", "self.next_is_whole()"))
        for start in found:
            ends = [e for e in (text.find("\n    }\n", start), text.find("\n}\n", start)) if e >= 0]
            end = min(ends) + 7
            for want in olds:
                i = text.find(want, start, end)
                if i >= 0:
                    text = text[:i] + new + text[i + len(want):]
                    done = True
                    break
            if done:
                break
        assert done, f"{ident}: {fn}: not found: {old!r}"
    assert text != files[file], f"{ident}: changes nothing"
    return {file: text}

def main():
    if sys.argv[1] == "list":
        for x in D: print(x[0], x[3], "|", x[5])
        return
    repo = sys.argv[2]
    files = {f: open(f"{repo}/{f}").read() for f in (S, P, H, I)}
    if sys.argv[1] == "check":
        bad = 0
        for x in D:
            try: plant(files, x)
            except AssertionError as e: print(e); bad += 1
        print(len(D), "defects,", bad, "do not apply")
        return
    for f, t in plant(files, next(x for x in D if x[0] == sys.argv[3])).items():
        open(f"{repo}/{f}", "w").write(t)

if __name__ == "__main__":
    main()
