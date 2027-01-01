//! Tests of the cut state alone: a region in memory, and a volume whose
//! blocks hold one word each. A world runs a program of changes, cuts,
//! completed and failed flushes and uploads against the state and
//! against two models: the volume as it was at each cut's instant, and
//! the rules of D7 for which cuts are held. After every step each held
//! cut must read, block by block, as the volume did at its instant when
//! uploaded onto the image of the last cut uploaded; and the held cuts
//! must be those the rules hold. A death at any store of the region
//! leaves the world to a new instance, which takes up the state and does
//! again what the death interrupted, as the kernel issues a request
//! again.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};

use super::*;

/// The volume's blocks: four words of a map, so that a pass over a map
/// meets several words and their summary.
const BLOCKS: u64 = 200;
const SIZE: u64 = BLOCKS * BLOCK_SIZE;
/// The boot the tests' states are begun in.
pub(crate) const BOOT: [u8; 16] = *b"the tests' boot.";
/// The owner of the tests' states.
const OWNER: Owner = Owner {
    volume: *b"the tests' disk.",
    boot: BOOT,
    start: *b"the tests' start",
};
/// Where a program's changes begin: twelve blocks, some at the edges of
/// a map's words, so that programs change the same blocks often.
const STARTS: [u64; 12] = [0, 1, 2, 62, 63, 64, 65, 126, 127, 128, 190, 197];

/// The chunks of [`HOLE_BLOCKS`] blocks that are holes of the image when
/// a world with holes begins (M2.4e): of the thirteen, the first, the
/// last (eight blocks inside the volume), runs of two and three, and
/// chunks next to the edges of a map's words. Every start of
/// [`STARTS`] but 190 lies in one or next to one.
const HOLE_CHUNKS: [u64; 8] = [0, 2, 3, 5, 7, 8, 9, 12];
/// Blocks that are zeros in a world with holes but lie in a chunk of
/// data, so that the set does not name them: a range that covers a
/// chunk in part names none of it.
const PART_HOLE: (u64, u64) = (100, 8);
/// The content of block `b` of a world with holes, where it is data.
const DATA: u64 = 1 << 40;

/// The ranges of blocks that a world with holes gives its state's
/// begin.
fn hole_ranges() -> Vec<(u64, u64)> {
    let mut ranges: Vec<(u64, u64)> = HOLE_CHUNKS
        .iter()
        .map(|&chunk| (chunk * HOLE_BLOCKS, HOLE_BLOCKS))
        .collect();
    ranges.push(PART_HOLE);
    ranges
}

/// Whether block `block` is zeros in a world with holes when it begins.
fn zero_at_begin(block: u64) -> bool {
    HOLE_CHUNKS.contains(&(block / HOLE_BLOCKS))
        || (PART_HOLE.0..PART_HOLE.0 + PART_HOLE.1).contains(&block)
}

/// The home image and the copies file, one word for each block: what a
/// death leaves as it was.
#[derive(Debug, Clone, Default)]
struct Disk {
    image: Vec<u64>,
    copies: BTreeMap<u32, u64>,
}

impl Copier for Disk {
    fn read_image(&mut self, first: u64, buf: &mut [u8]) -> io::Result<()> {
        for (i, block) in buf.chunks_mut(BLOCK_SIZE as usize).enumerate() {
            block[..8].copy_from_slice(&self.image[first as usize + i].to_le_bytes());
        }
        Ok(())
    }

    fn write_copies(&mut self, first: u32, buf: &[u8]) -> io::Result<()> {
        for (i, block) in buf.chunks(BLOCK_SIZE as usize).enumerate() {
            let mut word = [0u8; 8];
            word.copy_from_slice(&block[..8]);
            self.copies
                .insert(first + i as u32, u64::from_le_bytes(word));
        }
        Ok(())
    }
}

/// The state that marks cut `number` in these tests.
fn marked(number: u64) -> State {
    State {
        txg: 100 + number,
        root: [number; ROOT_WORDS],
    }
}

/// One step of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Write blocks `from` to `from + n`.
    Write(u64, u64),
    /// Zero them.
    Zero(u64, u64),
    /// Discard them.
    Discard(u64, u64),
    /// A cut's instant.
    Cut,
    /// The oldest flush under way completes.
    Flushed,
    /// The oldest flush under way fails: the volume fails.
    Fail,
    /// The cut being uploaded is uploaded and let go.
    Release,
    /// The pool's history went back past the cuts (a mismatch, D7):
    /// every held cut is let go, and the next cut counts the whole
    /// volume as changed (`abandon_all`). Only in the programs of
    /// [`program_with_mismatches`] (the review of #125, G1).
    Mismatch,
}

/// The rules of D7, independently of the state: the held cuts as
/// `(number, lo, phase)`, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Rules {
    held: Vec<(u64, u64, Phase)>,
    open_lo: u64,
}

impl Rules {
    /// A cut frozen while another's flush is under way takes that
    /// cut's map through the open map, and the other is not held.
    fn freeze(&mut self, number: u64) {
        if let Some(f) = self.held.iter().position(|c| c.2 == Phase::Flushing) {
            let (_, lo, _) = self.held.remove(f);
            if self.held.is_empty() {
                self.open_lo = lo;
            }
        }
        let lo = self.held.last().map_or(self.open_lo, |cut| cut.0);
        self.held.push((number, lo, Phase::Flushing));
    }

    fn flushed(&mut self, number: u64) {
        let Some(i) = self.held.iter().position(|c| c.0 == number) else {
            return;
        };
        if let Some(w) = self
            .held
            .iter()
            .position(|c| c.2 == Phase::Waiting && c.0 < number)
        {
            let lo = self.held[w].1;
            self.held[i].1 = self.held[i].1.min(lo);
            self.held[i].2 = Phase::Waiting;
            self.held.remove(w);
        } else if self.held.iter().any(|c| c.2 == Phase::Uploading) {
            self.held[i].2 = Phase::Waiting;
        } else {
            self.held[i].2 = Phase::Uploading;
        }
    }

    /// A cut whose flush failed gives its map to the open map.
    fn failed(&mut self, number: u64) {
        if let Some(i) = self.held.iter().position(|c| c.0 == number) {
            let (_, lo, _) = self.held.remove(i);
            if self.held.is_empty() {
                self.open_lo = lo;
            }
        }
    }

    fn uploading(&self) -> Option<u64> {
        self.held
            .iter()
            .find(|c| c.2 == Phase::Uploading)
            .map(|c| c.0)
    }

    fn release(&mut self) {
        let Some(u) = self.held.iter().position(|c| c.2 == Phase::Uploading) else {
            return;
        };
        let number = self.held[u].0;
        self.held.remove(u);
        if self.held.is_empty() {
            self.open_lo = number;
        }
        if let Some(w) = self.held.iter_mut().find(|c| c.2 == Phase::Waiting) {
            w.2 = Phase::Uploading;
        }
    }

    /// The oldest held cut is abandoned at the bound.
    fn abandon(&mut self) {
        if self.held.is_empty() {
            return;
        }
        let (_, lo, phase) = self.held.remove(0);
        let heir = if phase == Phase::Uploading {
            self.held
                .iter()
                .position(|c| c.2 == Phase::Waiting)
                .or_else(|| self.held.iter().position(|c| c.2 == Phase::Flushing))
        } else {
            (!self.held.is_empty()).then_some(0)
        };
        match heir {
            Some(h) => {
                self.held[h].1 = self.held[h].1.min(lo);
                if self.held[h].2 == Phase::Waiting {
                    self.held[h].2 = Phase::Uploading;
                }
            }
            None => self.open_lo = lo,
        }
    }

    /// A mismatch lets every held cut go, oldest first, each as at the
    /// bound: the open map ends with the lowest `lo`.
    fn mismatch(&mut self) {
        while !self.held.is_empty() {
            self.abandon();
        }
    }
}

/// A program's run: the state, the disk under it and the models.
struct World {
    region: MemRegion,
    state: CutState<MemRegion>,
    disk: Disk,
    mutants: Mutants,
    bound: u64,
    /// The volume at each cut's instant, and which of its blocks were
    /// discarded and not written since (any content will do).
    snaps: BTreeMap<u64, (Vec<u64>, Vec<bool>)>,
    discarded: Vec<bool>,
    /// The blocks a step has changed or discarded: the others hold what
    /// they held at the start in every cut, and are not read back.
    touched: Vec<bool>,
    /// For each block, the epochs in which it was written or zeroed.
    changes: Vec<BTreeSet<u64>>,
    /// The epochs that count the whole volume as changed: the first, of
    /// a state begun with nothing known, and the open epoch at each
    /// mismatch.
    whole: BTreeSet<u64>,
    /// The image the next upload goes onto: `None` where nothing was
    /// uploaded or a hole was.
    uploaded: Vec<Option<u64>>,
    rules: Rules,
    flushing: VecDeque<u64>,
    abandoned: u64,
    failed: bool,
    next_value: u64,
    deaths: u64,
    /// Whether the state began with the image's holes (M2.4e).
    holes: bool,
    /// The defects of discard tracking planted (M4.2).
    more: MoreMutants,
    /// For each block, its writes and discards: `(seq, epoch, discard)`,
    /// in order (M4.2): a cut whose epochs `(lo, number]` end, for the
    /// block, with a discard made after the last wipe holds it as
    /// discarded ([`World::discarded_in`]).
    events: Vec<Vec<(u64, u64, bool)>>,
    /// The sequence of the next event.
    seq: u64,
    /// The sequence at the last wipe of every discard bit: a death (the
    /// plane is in memory) or a mismatch.
    wiped: u64,
}

impl World {
    /// A world whose state begins with the holes of an image of data
    /// and holes (`holes`), or of an image of zeros with none. With
    /// holes the first and last blocks of every chunk, and of the zeros
    /// in a chunk of data, are read back, touched or not: a block of
    /// data that read as a hole's zeros would read 0, not its data.
    fn begun(mutants: u128, bound_blocks: u64, holes: bool) -> Self {
        let bound = bound_blocks * BLOCK_SIZE;
        let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
        let (state, image) = if holes {
            let state = CutState::begin_with(
                region.clone(),
                SIZE,
                bound,
                OWNER,
                Mutants(mutants),
                None,
                Some(&hole_ranges()),
            );
            let image = (0..BLOCKS)
                .map(|block| {
                    if zero_at_begin(block) {
                        0
                    } else {
                        DATA + block
                    }
                })
                .collect();
            (state, image)
        } else {
            let state = CutState::begin(region.clone(), SIZE, bound, OWNER, Mutants(mutants));
            (state, vec![0; BLOCKS as usize])
        };
        Self {
            region,
            state,
            disk: Disk {
                image,
                copies: BTreeMap::new(),
            },
            mutants: Mutants(mutants),
            bound,
            snaps: BTreeMap::new(),
            discarded: vec![false; BLOCKS as usize],
            touched: (0..BLOCKS)
                .map(|block| {
                    let edge = matches!(block % HOLE_BLOCKS, 0 | 15)
                        || block + 1 == BLOCKS
                        || block == PART_HOLE.0
                        || block + 1 == PART_HOLE.0 + PART_HOLE.1;
                    holes && edge
                })
                .collect(),
            changes: vec![BTreeSet::new(); BLOCKS as usize],
            whole: BTreeSet::from([1]),
            uploaded: vec![None; BLOCKS as usize],
            rules: Rules::default(),
            flushing: VecDeque::new(),
            abandoned: 0,
            failed: false,
            next_value: 1,
            deaths: 0,
            holes,
            more: MoreMutants::default(),
            events: vec![Vec::new(); BLOCKS as usize],
            seq: 1,
            wiped: 0,
        }
    }

    /// Plant `more` in the state, now and after each restart.
    fn plant_more(&mut self, more: u32) {
        self.more = MoreMutants(more);
        self.state.plant_more(self.more);
    }

    /// Record a write (`discard` false) or a discard of `from..end`.
    fn note(&mut self, from: u64, end: u64, discard: bool) {
        let epoch = self.state.count() + 1;
        for block in from..end {
            self.events[block as usize].push((self.seq, epoch, discard));
        }
        self.seq += 1;
    }

    /// Every discard bit is gone.
    fn wipe(&mut self) {
        self.wiped = self.seq;
        self.seq += 1;
    }

    /// Whether a cut of the epochs `(lo, number]` holds `block` as
    /// discarded: the last of its writes and discards in them is a
    /// discard made after the last wipe. Which the rules of
    /// `state/discard.rs` give: a write clears the open map's bit, and a
    /// heir takes a donor's bit masked by its own changed blocks.
    fn discarded_in(&self, lo: u64, number: u64, block: u64) -> bool {
        self.events[block as usize]
            .iter()
            .rev()
            .find(|&&(_, epoch, _)| lo < epoch && epoch <= number)
            .is_some_and(|&(seq, _, discard)| discard && seq >= self.wiped)
    }

    /// Run `step`; a death at a store leaves it to a new instance, which
    /// does it again.
    fn step(&mut self, step: Step) -> Result<(), String> {
        quiet_deaths();
        let value = self.next_value;
        // What the step is to do, to tell after a death whether it did.
        let cut = self.state.count() + 1;
        let uploading = self.rules.uploading();
        let held = self.state.held();
        let done = catch_unwind(AssertUnwindSafe(|| self.apply(step, value)));
        match done {
            Ok(result) => {
                self.next_value += 1;
                result?;
                self.check_rules(step)?;
            }
            Err(payload) => {
                if payload.downcast_ref::<Lost>().is_none() {
                    std::panic::resume_unwind(payload);
                }
                self.deaths += 1;
                // The discard bits are in memory: gone with the daemon.
                self.wipe();
                // What a reader beside the daemon sees at the store where
                // it died, before anything is finished: every held cut's
                // map whole, mid-taking too, and its content.
                self.region.revive();
                let view =
                    CutState::view(self.region.clone(), SIZE, self.bound, OWNER, self.mutants)
                        .map_err(|(e, _)| e.to_string())?;
                self.check_cuts(&view)
                    .map_err(|e| format!("read at the death in {step:?}: {e}"))?;
                self.restart(step, &held)?;
                self.adopt();
                // The kernel issues the request again: a change is done
                // again whole, a cut's flush makes the cut if its freeze
                // was not counted, and an upload not let go is let go.
                // The start's sync completed every flush under way.
                let again = match step {
                    Step::Cut => self.state.count() < cut,
                    Step::Release => uploading
                        .is_some_and(|number| self.state.held().iter().any(|c| c.number == number)),
                    Step::Flushed | Step::Fail => false,
                    _ => true,
                };
                if again {
                    self.apply(step, value)?;
                }
                self.next_value += 1;
                self.adopt();
            }
        }
        self.check_holes()?;
        self.check_content()
    }

    /// The hole set holds while a cut may read by it, and is dropped
    /// once none can: a held cut has `lo` 0, or none is held and the
    /// next cut's `lo` is 0 (M2.4e). A world without holes has none.
    fn check_holes(&self) -> Result<(), String> {
        let held = self.state.held();
        let needed = held.iter().any(|c| c.lo == 0)
            || (held.is_empty() && self.region.load(at::OPEN_LO) == 0);
        let want = match (self.holes, needed) {
            (false, _) => Holes::None,
            (true, true) => Holes::Held,
            (true, false) => Holes::Dropped,
        };
        let figures = self.state.figures();
        if figures.holes != want {
            return Err(format!(
                "the hole set is {:?}, and {want:?} with {held:?} held",
                figures.holes
            ));
        }
        let chunks = if self.holes {
            HOLE_CHUNKS.len() as u64
        } else {
            0
        };
        if figures.hole_chunks != chunks {
            return Err(format!(
                "the hole set names {} chunks, not {chunks}",
                figures.hole_chunks
            ));
        }
        Ok(())
    }

    fn apply(&mut self, step: Step, value: u64) -> Result<(), String> {
        if let Step::Write(from, n) | Step::Zero(from, n) | Step::Discard(from, n) = step {
            for block in from..(from + n).min(BLOCKS) {
                self.touched[block as usize] = true;
            }
        }
        match step {
            Step::Write(from, n) | Step::Zero(from, n) => {
                if self.failed {
                    return Ok(());
                }
                let content = if matches!(step, Step::Zero(..)) {
                    0
                } else {
                    value
                };
                let end = (from + n).min(BLOCKS);
                let epoch = self.state.count() + 1;
                for block in from..end {
                    self.changes[block as usize].insert(epoch);
                }
                self.note(from, end, false);
                if self.mutants.has(Mutants::COPY_AFTER_OVERWRITE) {
                    self.overwrite(from, end, content);
                }
                self.state
                    .change(from, end - from, &mut self.disk)
                    .map_err(|e| e.to_string())?;
                self.overwrite(from, end, content);
                self.count_abandoned();
            }
            Step::Discard(from, n) => {
                if self.failed {
                    return Ok(());
                }
                // Noted in the discard plane (M4.2); it changes no
                // content in the store.
                let end = (from + n).min(BLOCKS);
                for block in from..end {
                    self.discarded[block as usize] = true;
                }
                self.note(from, end, true);
                let noted = self.state.discard(from, end - from);
                if noted != end - from {
                    return Err(format!("{noted} blocks noted of {}", end - from));
                }
            }
            Step::Cut => {
                if self.failed {
                    return Ok(());
                }
                let number = self.state.count() + 1;
                self.snaps
                    .insert(number, (self.disk.image.clone(), self.discarded.clone()));
                let got = self.state.freeze(&marked(number), true);
                if got != number {
                    return Err(format!("frozen as {got}, the count's next is {number}"));
                }
                self.rules.freeze(number);
                self.flushing.push_back(number);
            }
            Step::Flushed => {
                if let Some(&number) = self.flushing.front() {
                    self.state.flushed(number);
                    self.rules.flushed(number);
                    self.flushing.pop_front();
                }
            }
            Step::Fail => {
                if self.flushing.is_empty() || self.failed {
                    return Ok(());
                }
                // Every flush under way fails with the volume; no death
                // comes after it in these programs.
                self.region.revive();
                self.failed = true;
                while let Some(number) = self.flushing.pop_front() {
                    self.state.flush_failed(number);
                    self.rules.failed(number);
                }
            }
            Step::Release => {
                let Some(number) = self.rules.uploading() else {
                    return Ok(());
                };
                self.upload(number)?;
                if !self.state.release(number) {
                    return Err(format!("cut {number} is not the one being uploaded"));
                }
                self.rules.release();
            }
            Step::Mismatch => {
                if self.failed {
                    return Ok(());
                }
                let epoch = self.state.count() + 1;
                let abandoned = self.state.abandon_all();
                self.wipe();
                self.whole.insert(epoch);
                self.rules.mismatch();
                self.abandoned += abandoned.len() as u64;
                // A flush under way still completes; its cut is not held,
                // and the state passes it by.
                self.flushing.clear();
            }
        }
        Ok(())
    }

    fn overwrite(&mut self, from: u64, end: u64, content: u64) {
        for block in from..end {
            self.disk.image[block as usize] = content;
            self.discarded[block as usize] = false;
        }
    }

    fn count_abandoned(&mut self) {
        let abandoned = self.state.figures().abandoned;
        while self.abandoned < abandoned {
            self.rules.abandon();
            self.abandoned += 1;
        }
    }

    /// What cut `number` reads for `block`: `None` where nothing was
    /// uploaded.
    fn read(&self, number: u64, block: u64) -> Result<Option<u64>, String> {
        self.read_in(&self.state, number, block)
    }

    /// The same, read through `state`.
    fn read_in(
        &self,
        state: &CutState<MemRegion>,
        number: u64,
        block: u64,
    ) -> Result<Option<u64>, String> {
        let read = state
            .read(number, block)
            .ok_or_else(|| format!("cut {number} is not held"))?;
        Ok(match read {
            Read::Unchanged => self.uploaded[block as usize],
            Read::Zero => Some(0),
            Read::Image => Some(self.disk.image[block as usize]),
            Read::Copy(slot) => Some(*self.disk.copies.get(&slot).ok_or_else(|| {
                format!("cut {number}, block {block}: slot {slot} never written")
            })?),
        })
    }

    /// Upload cut `number` onto the image, as the uploader reads it: in
    /// slices of a few blocks ([`CutState::slice_from`]), each block
    /// read and each run of zeros written as zeros. The slices hold the
    /// cut's map, every block once and in order; a block named for a
    /// read does not read as a hole's zeros, and every block of a run
    /// does.
    fn upload(&mut self, number: u64) -> Result<(), String> {
        let mut covered = Vec::new();
        let mut from = 0;
        loop {
            let slice = self
                .state
                .slice_from(number, from, 7)
                .ok_or_else(|| format!("cut {number} is not held"))?;
            let mut pieces: Vec<(u64, u64, bool)> = slice
                .blocks
                .iter()
                .map(|&block| (block, 1, false))
                .collect();
            pieces.extend(slice.zeroes.iter().map(|&(first, n)| (first, n, true)));
            pieces.extend(slice.discards.iter().map(|&(first, n)| (first, n, true)));
            pieces.sort_unstable();
            let map = self.state.map(number);
            let mut saved = 0;
            for &(first, n) in &slice.discards {
                for block in first..first + n {
                    let held = self.state.discarded(number);
                    if !held.contains(&block) {
                        return Err(format!(
                            "cut {number}, block {block}: in a run of discards, not held as one"
                        ));
                    }
                    saved += u64::from(map.contains(&block));
                }
            }
            if saved != slice.discard_saved {
                return Err(format!(
                    "cut {number}: {} discards saved a read, not {saved}",
                    slice.discard_saved
                ));
            }
            for (first, n, zeros) in pieces {
                if n == 0 {
                    return Err(format!("cut {number}: an empty run at {first}"));
                }
                for block in first..first + n {
                    let read = self.state.read(number, block);
                    if zeros != (read == Some(Read::Zero)) {
                        return Err(format!(
                            "cut {number}, block {block}: in a run of zeros {zeros}, reads {read:?}"
                        ));
                    }
                    self.uploaded[block as usize] = self.read(number, block)?;
                    covered.push(block);
                }
            }
            match slice.next {
                Some(next) if next <= from => {
                    return Err(format!(
                        "cut {number}: the slice from {from} goes on from {next}"
                    ));
                }
                Some(next) => from = next,
                None => break,
            }
        }
        let mut map = self.state.map(number);
        map.extend(self.state.discarded(number));
        map.sort_unstable();
        map.dedup();
        if covered != map {
            return Err(format!(
                "cut {number}: its slices hold {covered:?}, and its map and discards are {map:?}"
            ));
        }
        Ok(())
    }

    /// A new instance takes up the state after a death at a store in
    /// `step`, before which `held` were held.
    fn restart(&mut self, step: Step, held: &[HeldCut]) -> Result<(), String> {
        self.region.revive();
        let before = self.state.held();
        self.state = CutState::restore(self.region.clone(), SIZE, self.bound, OWNER, self.mutants)
            .map_err(|(e, _)| e.to_string())?;
        self.state.plant_more(self.more);
        // Flushes under way are done by the start's sync.
        self.flushing.clear();
        let after = self.state.held();
        if after.iter().any(|c| c.phase == Phase::Flushing) {
            return Err(format!(
                "after a start a cut's flush is still under way: {after:?}"
            ));
        }
        if !after.is_empty() && !after.iter().any(|c| c.phase == Phase::Uploading) {
            return Err(format!("after a start no cut is being uploaded: {after:?}"));
        }
        // No cut is lost by a death but the one being uploaded, whose
        // abandoning or release the death interrupted; one that a newer
        // cut replaced, taking its map, when the start's sync completed
        // their flushes; one whose flush was under way, which a freeze
        // lets go; and at the bound, in a change, the oldest cuts. A cut
        // whose freeze the death interrupted is held whole or not
        // counted.
        for (i, cut) in before.iter().enumerate() {
            if after.iter().any(|c| c.number == cut.number) {
                continue;
            }
            let replaced = cut.phase != Phase::Uploading
                && after
                    .iter()
                    .any(|c| c.number > cut.number && c.lo <= cut.lo);
            let let_go = cut.phase == Phase::Uploading
                || (cut.phase == Phase::Flushing && step == Step::Cut)
                || step == Step::Mismatch;
            let at_bound = matches!(step, Step::Write(..) | Step::Zero(..))
                && before[..i]
                    .iter()
                    .all(|older| !after.iter().any(|c| c.number == older.number));
            if !(replaced || let_go || at_bound) {
                return Err(format!(
                    "a death at {step:?} lost cut {} ({:?}): held before {before:?}, after {after:?}",
                    cut.number, cut.phase
                ));
            }
        }
        // The cuts abandoned: in a change or a mismatch, the oldest cuts
        // held before it that are lost, each once; in any other step,
        // none. This
        // world's copier never refuses, so a change abandons only at the
        // bound, oldest first. A refused copy lets go the newest cuts
        // instead, which this check would have to know if the world
        // refused copies; its count across a death is held by
        // `a_death_while_a_refused_copy_lets_a_cut_go_counts_it_once`.
        let lost_oldest = held
            .iter()
            .take_while(|cut| !after.iter().any(|c| c.number == cut.number))
            .count() as u64;
        let abandoned = if matches!(step, Step::Write(..) | Step::Zero(..) | Step::Mismatch) {
            lost_oldest
        } else {
            0
        };
        let counted = self.state.figures().abandoned;
        if counted != self.abandoned + abandoned {
            return Err(format!(
                "a death at {step:?} left {counted} cuts abandoned, not {}: held before the step {held:?}, after {after:?}",
                self.abandoned + abandoned
            ));
        }
        let count = self.state.count();
        if count > self.snaps.keys().last().copied().unwrap_or(0) {
            return Err(format!("count {count} with no instant for it"));
        }
        if let Some(newest) = self.snaps.keys().last() {
            if count == *newest && !after.iter().any(|c| c.number == count) && step == Step::Cut {
                return Err(format!(
                    "cut {count} is counted and not held after a death in its freeze"
                ));
            }
        }
        Ok(())
    }

    /// After a death, the rules take the held cuts the restart left
    /// (checked in `restart`), and the step done again is not checked
    /// against them.
    fn adopt(&mut self) {
        self.rules.held = self
            .state
            .held()
            .iter()
            .map(|c| (c.number, c.lo, c.phase))
            .collect();
        self.rules.open_lo = self.region.load(at::OPEN_LO);
        self.flushing = self
            .state
            .held()
            .iter()
            .filter(|c| c.phase == Phase::Flushing)
            .map(|c| c.number)
            .collect();
        self.abandoned = self.state.figures().abandoned;
    }

    fn check_rules(&self, step: Step) -> Result<(), String> {
        let held: Vec<(u64, u64, Phase)> = self
            .state
            .held()
            .iter()
            .map(|c| (c.number, c.lo, c.phase))
            .collect();
        if held != self.rules.held {
            return Err(format!(
                "after {step:?} the state holds {held:?}, and the rules {:?}",
                self.rules.held
            ));
        }
        Ok(())
    }

    /// Every held cut, uploaded onto the image that the held cuts
    /// before it make, is the volume at its instant, and carries the
    /// state that marked it.
    fn check_content(&self) -> Result<(), String> {
        self.check_cuts(&self.state)
    }

    /// The blocks written or zeroed in the epochs `(lo, number]`, or
    /// every block if the whole volume counts as changed in them.
    fn model_map(&self, lo: u64, number: u64) -> Vec<u64> {
        if self.whole.range(lo + 1..=number).next().is_some() {
            return (0..BLOCKS).collect();
        }
        (0..BLOCKS)
            .filter(|&block| {
                self.changes[block as usize]
                    .range(lo + 1..=number)
                    .next()
                    .is_some()
            })
            .collect()
    }

    /// The same check of the held cuts of `state`, which may be a view
    /// of the region at a death: each held cut's map is the blocks
    /// changed in its epochs, and the cut reads as the volume was at its
    /// instant.
    fn check_cuts(&self, state: &CutState<MemRegion>) -> Result<(), String> {
        let mut base = self.uploaded.clone();
        for cut in state.held() {
            let map = state.map(cut.number);
            let want = self.model_map(cut.lo, cut.number);
            if map != want {
                return Err(format!(
                    "cut {} ({:?}, lo {}): its map is {map:?}, and the blocks changed in its \
                     epochs are {want:?}",
                    cut.number, cut.phase, cut.lo
                ));
            }
            if cut.state != marked(cut.number) {
                return Err(format!(
                    "cut {} carries group {}",
                    cut.number, cut.state.txg
                ));
            }
            let Some((volume, discarded)) = self.snaps.get(&cut.number) else {
                return Err(format!("cut {} has no instant", cut.number));
            };
            for block in 0..BLOCKS {
                if !self.touched[block as usize] {
                    continue;
                }
                // M4.2: a block the cut holds as discarded reads as
                // zeros; one it does not reads as the volume did at its
                // instant, unless it was discarded then (R6: any content
                // will do). A copy or the image is the content at the
                // instant whatever the discards (a discard changes
                // nothing in the store).
                let how = state.read(cut.number, block);
                let want_hole = self.discarded_in(cut.lo, cut.number, block);
                let fail = |read: Option<u64>, why: &str| {
                    Err(format!(
                        "cut {} ({:?}, lo {}), block {block}: reads {read:?} ({how:?}), {why}; \
                         held {:?}",
                        cut.number,
                        cut.phase,
                        cut.lo,
                        state.held()
                    ))
                };
                let want = volume[block as usize];
                match how {
                    Some(Read::Zero) if want_hole => continue,
                    _ if want_hole => {
                        return fail(None, "and it was discarded in its epochs");
                    }
                    Some(Read::Image | Read::Copy(_)) => {
                        let read = self.read_in(state, cut.number, block)?;
                        if read != Some(want) {
                            return fail(read, &format!("the volume held {want} at its instant"));
                        }
                    }
                    _ if discarded[block as usize] => {}
                    Some(Read::Unchanged) => {
                        if base[block as usize] != Some(want) {
                            return fail(
                                base[block as usize],
                                &format!("the volume held {want} at its instant"),
                            );
                        }
                    }
                    _ => {
                        let read = self.read_in(state, cut.number, block)?;
                        if read != Some(want) {
                            return fail(read, &format!("the volume held {want} at its instant"));
                        }
                    }
                }
            }
            for block in map {
                base[block as usize] = self.read_in(state, cut.number, block)?;
            }
        }
        Ok(())
    }
}

/// A death at a store panics with [`Lost`], which the world catches: the
/// panic hook says nothing of it, and passes every other panic on.
pub(crate) fn quiet_deaths() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if info.payload().downcast_ref::<Lost>().is_none() {
                default(info);
            }
        }));
    });
}

/// A program of `len` steps from `seed`.
fn program(seed: u64, len: usize) -> Vec<Step> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    (0..len)
        .map(|_| {
            let roll = next() % 100;
            let from = STARTS[(next() % STARTS.len() as u64) as usize];
            let n = 1 + next() % 3;
            match roll {
                0..=34 => Step::Write(from, n),
                35..=39 => Step::Zero(from, n),
                40..=49 => Step::Discard(from, n),
                50..=67 => Step::Cut,
                68..=83 => Step::Flushed,
                84..=85 => Step::Fail,
                _ => Step::Release,
            }
        })
        .collect()
}

/// A program of `len` steps from `seed` as [`program`] makes it, with
/// about one step in twelve a mismatch in its place (the review of
/// #125, G1): every held cut let go while the hole set may hold.
fn program_with_mismatches(seed: u64, len: usize) -> Vec<Step> {
    let mut x = seed.wrapping_mul(0xd1b5_4a32_d192_ed03) | 1;
    program(seed, len)
        .into_iter()
        .map(|step| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            if x.is_multiple_of(12) {
                Step::Mismatch
            } else {
                step
            }
        })
        .collect()
}

/// Run `steps` with a death at store `death` (counted from the
/// program's first step), if one is given.
fn run(
    steps: &[Step],
    mutants: u128,
    bound_blocks: u64,
    death: Option<u64>,
) -> Result<World, String> {
    run_in(false, steps, mutants, bound_blocks, death)
}

/// The same in a world with holes, or not.
fn run_in(
    holes: bool,
    steps: &[Step],
    mutants: u128,
    bound_blocks: u64,
    death: Option<u64>,
) -> Result<World, String> {
    run_with(holes, steps, mutants, 0, bound_blocks, death)
}

/// The same with `more` planted, the defects of discard tracking.
fn run_with(
    holes: bool,
    steps: &[Step],
    mutants: u128,
    more: u32,
    bound_blocks: u64,
    death: Option<u64>,
) -> Result<World, String> {
    let mut world = World::begun(mutants, bound_blocks, holes);
    world.plant_more(more);
    if let Some(death) = death {
        world.region.die_at(death);
    }
    for (i, step) in steps.iter().enumerate() {
        world
            .step(*step)
            .map_err(|e| format!("step {i} ({step:?}): {e}"))?;
    }
    Ok(world)
}

/// The stores a run of `steps` makes with no death.
fn stores_of(steps: &[Step], mutants: u128, bound_blocks: u64) -> u64 {
    stores_in(false, steps, mutants, bound_blocks)
}

/// The same in a world with holes, or not.
fn stores_in(holes: bool, steps: &[Step], mutants: u128, bound_blocks: u64) -> u64 {
    let world = World::begun(mutants, bound_blocks, holes);
    let base = world.region.stores();
    drop(world);
    match run_in(holes, steps, mutants, bound_blocks, None) {
        Ok(world) => world.region.stores() - base,
        Err(_) => 0,
    }
}

/// Whether some seed below `seeds`, with no death or with one at some
/// store, fails under `mutants`.
fn caught(mutants: u128, seeds: u64, bound_blocks: u64, deaths: bool) -> Option<String> {
    for seed in 0..seeds {
        let steps = program(seed, 60);
        if let Err(e) = run(&steps, mutants, bound_blocks, None) {
            return Some(format!("seed {seed}: {e}"));
        }
        if deaths {
            let stores = stores_of(&steps, 0, bound_blocks);
            for death in 0..stores {
                if let Err(e) = run(&steps, mutants, bound_blocks, Some(death)) {
                    return Some(format!("seed {seed}, death at store {death}: {e}"));
                }
            }
        }
    }
    None
}

/// Over random programs, with the bound at 2 blocks (reached often) and
/// at 64 (never), every held cut reads as the volume at its instant, and
/// the held cuts are those the rules hold.
#[test]
fn every_held_cut_reads_as_the_volume_at_its_instant() {
    for holes in [false, true] {
        for bound in [2, 64] {
            for seed in 0..300 {
                let steps = program(seed, 80);
                if let Err(e) = run_in(holes, &steps, 0, bound, None) {
                    panic!("holes {holes}, bound {bound}, seed {seed}: {e}");
                }
            }
        }
    }
}

/// Programs of `seeds` seeds with the daemon lost at every store of the
/// region, each in a run of its own: the next instance takes up the
/// state, and does again the step the death interrupted. With and
/// without the image's holes (M2.4e). The runs.
fn deaths_at_every_store(seeds: std::ops::Range<u64>) -> u64 {
    let mut runs = 0;
    for holes in [false, true] {
        for bound in [2, 64] {
            for seed in seeds.clone() {
                let steps = program(seed, 50);
                let stores = stores_in(holes, &steps, 0, bound);
                for death in 0..stores {
                    runs += 1;
                    if let Err(e) = run_in(holes, &steps, 0, bound, Some(death)) {
                        panic!(
                            "holes {holes}, bound {bound}, seed {seed}, death at store {death}: {e}"
                        );
                    }
                }
            }
        }
    }
    runs
}

/// The same with the daemon lost at every store of the region: six
/// programs for each bound, every store of each.
#[test]
fn a_death_at_any_store_leaves_every_held_cut_whole() {
    let runs = deaths_at_every_store(0..6);
    assert!(runs > 1000, "{runs} runs");
}

/// The same over forty programs for each bound (some two minutes in a
/// debug build): run by hand, `--ignored`.
#[test]
#[ignore]
fn a_death_at_any_store_leaves_every_held_cut_whole_over_forty_programs() {
    deaths_at_every_store(0..40);
}

/// The first cut of a new state holds the whole volume; uploaded, it
/// leaves the cuts after it their own changes.
const UPLOADED_FIRST: [Step; 3] = [Step::Cut, Step::Flushed, Step::Release];

/// A program of fixed steps for the defects that random programs reach
/// rarely: the review's case of the bound (design §5.2), with a bound of
/// two blocks. Blocks 0 and 2 change for cut 2, which is being uploaded;
/// blocks 1 and 2 for cut 3, which waits, so that block 2 is copied for
/// cut 2. Then block 0 is written: a copy for cut 2 alone, since block 0
/// did not change between the two instants, and the copies are at the
/// bound. Then block 1, which cut 3 needs copied: cut 2 is abandoned, and
/// cut 3 takes its map and with it the copy of block 0, which it now
/// reads; the copy of block 2 is freed, being of a block in cut 3's own
/// map, and that leaves room under the bound for block 1's.
fn the_reviews_case() -> Vec<Step> {
    let mut steps = UPLOADED_FIRST.to_vec();
    steps.extend([
        Step::Write(0, 1),
        Step::Write(2, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(1, 1),
        Step::Write(2, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(0, 1),
        Step::Write(1, 1),
    ]);
    steps
}

/// A copy made while the newer cut's flush runs, of a block outside that
/// cut's own map that did not change between the two instants, is the
/// newer cut's content too, and stays when the newer cut replaces the
/// one that waits. Block 1 changes for cut 3, which waits; while cut 4's
/// flush is under way block 1 is written, a copy for cut 3; then cut 4's
/// flush completes, and cut 4 takes cut 3's map and reads that copy.
fn a_copy_the_replacing_cut_needs() -> Vec<Step> {
    let mut steps = UPLOADED_FIRST.to_vec();
    steps.extend([
        Step::Write(0, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(1, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(2, 1),
        Step::Cut,
        Step::Write(1, 1),
        Step::Flushed,
    ]);
    steps
}

/// A cut that replaces the one that waits takes a map of three words
/// of bits into its own of four: the move passes over several words,
/// each with a store into the larger map and one into the smaller, and
/// then the cut that replaced reads copies of blocks it took.
fn a_taking_over_several_words() -> Vec<Step> {
    let mut steps = UPLOADED_FIRST.to_vec();
    steps.extend([
        Step::Write(0, 1),
        Step::Write(64, 1),
        Step::Write(128, 1),
        Step::Write(192, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(1, 1),
        Step::Write(65, 1),
        Step::Write(129, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(2, 1),
        Step::Write(66, 1),
        Step::Write(130, 1),
        Step::Write(193, 1),
        Step::Cut,
        Step::Flushed,
        Step::Release,
        Step::Write(1, 1),
        Step::Write(129, 1),
    ]);
    steps
}

/// Never a fourth cut (design §5.2): cut 4's flush is under way when cut
/// 5's instant comes, so cut 5 takes cut 4's map and cut 4 is no longer
/// held; cut 3 waits, untouched. Then the flushes fail: `first_fails`,
/// cut 4's fails, and with the volume cut 5's; otherwise cut 4's
/// completes and cut 5's fails. Either way cut 3 is the newest good one.
fn a_flush_fails_after_a_fourth_instant(first_fails: bool) -> Vec<Step> {
    let mut steps = UPLOADED_FIRST.to_vec();
    steps.extend([
        Step::Write(0, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(1, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(2, 1),
        Step::Cut,
        Step::Write(1, 1),
        Step::Write(3, 1),
        Step::Cut,
        Step::Write(0, 1),
    ]);
    if !first_fails {
        steps.push(Step::Flushed);
    }
    steps.push(Step::Fail);
    steps
}

/// The fixed programs, each with its bound in blocks.
fn fixed_programs() -> [(&'static str, Vec<Step>, u64); 5] {
    [
        ("the review's case", the_reviews_case(), 2),
        (
            "a copy the replacing cut needs",
            a_copy_the_replacing_cut_needs(),
            64,
        ),
        (
            "a taking over several words",
            a_taking_over_several_words(),
            64,
        ),
        (
            "the first flush fails after a fourth instant",
            a_flush_fails_after_a_fourth_instant(true),
            64,
        ),
        (
            "the second flush fails after a fourth instant",
            a_flush_fails_after_a_fourth_instant(false),
            64,
        ),
    ]
}

#[test]
fn the_rules_of_the_bound_and_of_replacing_hold_on_fixed_programs() {
    for (name, steps, bound) in fixed_programs() {
        let stores = stores_of(&steps, 0, bound);
        assert!(stores > 0, "{name}: no run");
        for death in 0..stores {
            if let Err(e) = run(&steps, 0, bound, Some(death)) {
                panic!("{name}, death at {death}: {e}");
            }
        }
    }
    let world = run(&the_reviews_case(), 0, 2, None).expect("runs");
    assert_eq!(
        world.state.figures().abandoned,
        1,
        "cut 2 is abandoned at the bound"
    );
    assert_eq!(
        world
            .state
            .held()
            .iter()
            .map(|c| (c.number, c.lo, c.phase))
            .collect::<Vec<_>>(),
        vec![(3, 1, Phase::Uploading)]
    );
    assert!(matches!(world.state.read(3, 0), Some(Read::Copy(_))));
    assert!(matches!(world.state.read(3, 1), Some(Read::Copy(_))));
    assert_eq!(world.state.figures().copied, 2 * BLOCK_SIZE);
    let world = run(&a_copy_the_replacing_cut_needs(), 0, 64, None).expect("runs");
    assert_eq!(
        world
            .state
            .held()
            .iter()
            .map(|c| (c.number, c.lo, c.phase))
            .collect::<Vec<_>>(),
        vec![(2, 1, Phase::Uploading), (4, 2, Phase::Waiting)]
    );
    assert!(matches!(world.state.read(4, 1), Some(Read::Copy(_))));
    let world = run(&a_taking_over_several_words(), 0, 64, None).expect("runs");
    assert_eq!(
        world.state.map(4),
        vec![1, 2, 65, 66, 129, 130, 193],
        "cut 4's map, its own and cut 3's"
    );
    assert!(matches!(world.state.read(4, 129), Some(Read::Copy(_))));
    for first_fails in [true, false] {
        let world = run(
            &a_flush_fails_after_a_fourth_instant(first_fails),
            0,
            64,
            None,
        )
        .expect("runs");
        assert_eq!(
            world
                .state
                .held()
                .iter()
                .map(|c| (c.number, c.lo, c.phase))
                .collect::<Vec<_>>(),
            vec![(2, 1, Phase::Uploading), (3, 2, Phase::Waiting)],
            "first fails: {first_fails}"
        );
        assert!(matches!(world.state.read(3, 1), Some(Read::Copy(_))));
    }
}

/// Each defect of the cut state is noticed: by the random programs, by
/// a death at some store, or by the fixed programs.
#[test]
fn the_tests_notice_each_defect_of_the_cut_state() {
    let fixed = |mutants: u128| -> Option<String> {
        for (name, steps, bound) in fixed_programs() {
            if let Err(e) = run(&steps, mutants, bound, None) {
                return Some(format!("{name}: {e}"));
            }
        }
        None
    };
    for (name, mutant, deaths) in [
        ("no record of a copy", Mutants::COPY_UNRECORDED, true),
        (
            "a copy made after the overwrite",
            Mutants::COPY_AFTER_OVERWRITE,
            false,
        ),
        (
            "an abandoned map dropped",
            Mutants::ABANDONED_MAP_DROPPED,
            false,
        ),
        (
            "a replaced cut's map dropped",
            Mutants::REPLACED_MAP_DROPPED,
            false,
        ),
        (
            "the abandoned cut's copies all freed",
            Mutants::ABANDONED_COPIES_FREED,
            false,
        ),
        (
            "the replaced cut's copies all freed",
            Mutants::REPLACED_COPIES_FREED,
            false,
        ),
        (
            "an abandoned map given to a flushing cut while one waits",
            Mutants::ABANDONED_TO_FLUSHING,
            false,
        ),
        (
            "an abandoned map put in the open map while a flush is under way",
            Mutants::ABANDONED_TO_OPEN,
            false,
        ),
        (
            "the waiting cut replaced at the newer one's instant",
            Mutants::REPLACED_AT_INSTANT,
            false,
        ),
        (
            "a freeze that a death can split",
            Mutants::FREEZE_SPLIT,
            true,
        ),
        // "A map's summary noted after the block's bit" and "a map moved
        // with each word cleared before it is set" are inside the proved
        // code, which carries no flag: `crates/skyzfs-proved/defects` has
        // each as a patch, and CI requires that a test here fails on it.
        (
            "a map let go and not cleared",
            Mutants::MAP_NOT_CLEARED,
            false,
        ),
    ] {
        let seen = fixed(mutant)
            .or_else(|| caught(mutant, 200, 2, false))
            .or_else(|| deaths.then(|| caught(mutant, 20, 2, true)).flatten());
        assert!(seen.is_some(), "{name}: not noticed");
    }
}

/// Each defect of discard tracking (M4.2) is noticed by the random
/// programs, with and without holes, at a bound reached often and at one
/// never reached, or by a death at some store.
#[test]
fn the_tests_notice_each_defect_of_discard_tracking() {
    let caught_with = |more: u32, deaths: bool| -> Option<String> {
        for holes in [false, true] {
            for bound in [2, 64] {
                for seed in 0..200 {
                    let steps = program(seed, 60);
                    if let Err(e) = run_with(holes, &steps, 0, more, bound, None) {
                        return Some(format!("holes {holes}, bound {bound}, seed {seed}: {e}"));
                    }
                    if deaths && seed < 10 {
                        let stores = stores_in(holes, &steps, 0, bound);
                        for death in 0..stores {
                            if let Err(e) = run_with(holes, &steps, 0, more, bound, Some(death)) {
                                return Some(format!(
                                    "holes {holes}, bound {bound}, seed {seed}, death {death}: {e}"
                                ));
                            }
                        }
                    }
                }
            }
        }
        None
    };
    let mut missed = Vec::new();
    for (name, more) in [
        (
            "a write that keeps the discard bit",
            MoreMutants::DISCARD_KEEPS_ON_WRITE,
        ),
        ("a heir's bits not masked", MoreMutants::GIVE_NO_MASK),
        (
            "a map let go with its discard bits",
            MoreMutants::D_NOT_CLEARED_AT_LET_GO,
        ),
        (
            "the plane walked by the changed blocks' summary",
            MoreMutants::D_BY_C_SUMMARY,
        ),
        (
            "the open map's discard bits left to the next cut",
            MoreMutants::DISCARD_NOT_FROZEN,
        ),
        (
            "no copy for a block a held cut discarded",
            MoreMutants::DISCARD_COPY_SKIPPED,
        ),
    ] {
        if caught_with(more, false)
            .or_else(|| caught_with(more, true))
            .is_none()
        {
            missed.push(name);
        }
    }
    assert!(missed.is_empty(), "not noticed: {missed:?}");
}

/// Discards in words where no block changed (blocks 130, 131 and 197):
/// frozen with their cut, given whole to the heir that takes a waiting
/// cut's map, and gone with a map let go, so that a cut frozen later in
/// that map holds none of them. With `more` planted.
fn discards_where_no_block_changed(more: u32) -> Result<(), String> {
    let mut steps = UPLOADED_FIRST.to_vec();
    steps.extend([
        Step::Write(0, 1),
        Step::Discard(130, 2),
        Step::Cut,
        Step::Flushed,
        Step::Write(1, 1),
        Step::Discard(197, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(2, 1),
        Step::Cut,
        Step::Flushed,
    ]);
    let mut world = run_with(false, &steps, 0, more, 64, None)?;
    let held: Vec<(u64, Vec<u64>)> = world
        .state
        .held()
        .iter()
        .map(|c| (c.number, world.state.discarded(c.number)))
        .collect();
    if held != [(2, vec![130, 131]), (4, vec![197])] {
        return Err(format!("held with their discards: {held:?}"));
    }
    for step in [
        Step::Release,
        Step::Release,
        Step::Write(3, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(4, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(5, 1),
        Step::Cut,
        Step::Flushed,
    ] {
        world.step(step)?;
    }
    let held: Vec<(u64, Vec<u64>)> = world
        .state
        .held()
        .iter()
        .map(|c| (c.number, world.state.discarded(c.number)))
        .collect();
    if held != [(5, vec![]), (7, vec![])] {
        return Err(format!(
            "after both let go, held with their discards: {held:?}"
        ));
    }
    Ok(())
}

#[test]
fn a_discard_where_no_block_changed_moves_and_goes_with_its_map() {
    if let Err(e) = discards_where_no_block_changed(0) {
        panic!("{e}");
    }
    for (name, more) in [
        (
            "the plane walked by the changed blocks' summary",
            MoreMutants::D_BY_C_SUMMARY,
        ),
        (
            "a map let go with its discard bits",
            MoreMutants::D_NOT_CLEARED_AT_LET_GO,
        ),
        (
            "the open map's discard bits left to the next cut",
            MoreMutants::DISCARD_NOT_FROZEN,
        ),
    ] {
        assert!(
            discards_where_no_block_changed(more).is_err(),
            "{name}: not noticed"
        );
    }
}

/// A region of another version is refused, and one with no magic, one
/// of another volume's size or identity, and one begun in another boot,
/// each unless its check is planted away; the region comes back with
/// the reason.
#[test]
fn a_region_of_another_version_volume_or_boot_is_refused() {
    let bound = 2 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
    let refused = |size: u64, owner: Owner, mutants: u128| {
        CutState::restore(region.clone(), size, bound, owner, Mutants(mutants))
            .err()
            .map(|(e, _)| e)
    };
    assert_eq!(refused(SIZE, OWNER, 0), Some(RegionError::Empty));
    let _ = CutState::begin(region.clone(), SIZE, bound, OWNER, Mutants(0));
    assert_eq!(refused(SIZE, OWNER, 0), None);
    assert!(matches!(
        refused(SIZE * 2, OWNER, 0),
        Some(RegionError::Shape(_))
    ));
    let mut another_boot = OWNER;
    another_boot.boot[15] ^= 1;
    assert_eq!(refused(SIZE, another_boot, 0), Some(RegionError::Boot));
    assert_eq!(refused(SIZE, another_boot, Mutants::BOOT_UNCHECKED), None);
    let mut another_volume = OWNER;
    another_volume.volume[0] ^= 1;
    assert_eq!(
        refused(SIZE, another_volume, 0),
        Some(RegionError::Identity)
    );
    assert_eq!(
        refused(SIZE, another_volume, Mutants::IDENTITY_UNCHECKED),
        None
    );
    let mut other = region.clone();
    // Version 1 kept no state id (M2.4): it is read no more, and its
    // volume counts as changed once.
    other.store(at::VERSION, 1);
    assert_eq!(refused(SIZE, OWNER, 0), Some(RegionError::Version(1)));
    other.store(at::VERSION, VERSION + 1);
    assert_eq!(
        refused(SIZE, OWNER, 0),
        Some(RegionError::Version(VERSION + 1))
    );
    let Err((_, back)) = CutState::restore(other.clone(), SIZE, bound, OWNER, Mutants(0)) else {
        panic!("a region of another version was taken up");
    };
    assert_eq!(back.load(at::VERSION), VERSION + 1);
}

/// Store the count of the state in `region` as it is after `made` cuts,
/// all let go: making them would take too long. The open map stays.
pub(in crate::inplace) fn count_as_made(region: &MemRegion, made: u64) {
    let mut region = region.clone();
    let open = region.load(at::COUNT) >> OPEN_SHIFT;
    region.store(at::COUNT, made | (open << OPEN_SHIFT));
    region.store(at::OPEN_LO, made);
}

/// A state of 2^31 cuts is taken up, and one of a cut more is refused
/// and left as it was, whichever map is the open one (its number is in
/// the count's word): a record keeps a cut's number in 32 bits, so the
/// cuts of the next serve must have room. Not checking the count is
/// noticed.
#[test]
fn a_state_past_the_most_cuts_a_start_takes_up_is_refused() {
    assert_eq!(MOST_CUTS_AT_START, 2_147_483_648);
    for open_moved in [false, true] {
        let region = refusing_region();
        let state = if open_moved {
            first_uploaded(&region).0
        } else {
            begun_in(&region)
        };
        assert_eq!(open_map(&region) != 0, open_moved);
        drop(state);
        let taken = |mutants: u128| {
            CutState::view(
                region.clone(),
                SIZE,
                REFUSING_BOUND,
                OWNER,
                Mutants(mutants),
            )
            .map(|state| state.count())
            .map_err(|(e, _)| e)
        };
        count_as_made(&region, MOST_CUTS_AT_START);
        assert_eq!(taken(0), Ok(MOST_CUTS_AT_START));
        for past in [MOST_CUTS_AT_START + 1, 1 << 32, (1 << OPEN_SHIFT) - 1] {
            count_as_made(&region, past);
            let before: Vec<u64> = (0..region.words()).map(|at| region.load(at)).collect();
            assert_eq!(taken(0), Err(RegionError::Count(past)));
            let after: Vec<u64> = (0..region.words()).map(|at| region.load(at)).collect();
            assert_eq!(after, before, "a refused state is left as it was");
            assert_eq!(
                taken(Mutants::COUNT_UNCHECKED),
                Ok(past),
                "a count not checked is not noticed"
            );
        }
    }
}

/// A state is named by the start that began it, and keeps that name
/// when a later start takes it up under its own token; a state begun
/// anew takes its own start's. Numbers of cuts begin again with every
/// state, so the name and a number say which cut an upload holds
/// (M2.4).
#[test]
fn a_state_keeps_the_name_of_the_start_that_began_it() {
    let bound = 2 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
    let state = CutState::begin(region, SIZE, bound, OWNER, Mutants(0));
    assert_eq!(state.id(), OWNER.start);
    let later = Owner {
        start: *b"a later start...",
        ..OWNER
    };
    let Ok(state) = CutState::view(state.into_region(), SIZE, bound, OWNER, Mutants(0)) else {
        panic!("the begun state was not read");
    };
    let state = state.take_up(later.start);
    assert_eq!(state.id(), OWNER.start, "taken up under a later token");
    let Ok(state) = CutState::view(state.into_region(), SIZE, bound, later, Mutants(0)) else {
        panic!("the state was not read under the token that took it up");
    };
    assert_eq!(state.id(), OWNER.start, "read under the later token");
    let state = CutState::begin(state.into_region(), SIZE, bound, later, Mutants(0));
    assert_eq!(state.id(), later.start, "begun anew");
}

/// A new state counts the whole volume as changed: its first cut's map
/// is every block, and reads the volume as it is.
#[test]
fn a_new_states_first_cut_holds_the_whole_volume() {
    let steps = [Step::Write(3, 1), Step::Cut, Step::Flushed];
    let world = run(&steps, 0, 64, None).expect("runs");
    assert_eq!(world.state.map(1), (0..BLOCKS).collect::<Vec<_>>());
    let world = run(
        &[
            Step::Write(3, 1),
            Step::Cut,
            Step::Flushed,
            Step::Release,
            Step::Write(5, 1),
            Step::Cut,
        ],
        0,
        64,
        None,
    )
    .expect("runs");
    assert_eq!(
        world.state.map(2),
        vec![5],
        "the second cut's map is its own changes"
    );
}

/// The locked region for a TiB at 4 KiB blocks with the default bound:
/// 130 MiB of maps and their summaries, 16 MiB of records, 2 MiB of the
/// hole set (a bit for 64 KiB, M2.4e), the imports' note, and a header. A
/// state of version 2 has no hole set, and one of version 3 no note.
#[test]
fn the_state_of_a_tebibyte_takes_148_mib() {
    const MIB: u64 = 1 << 20;
    let size = 1u64 << 40;
    let blocks = size / BLOCK_SIZE;
    let bound = default_bound(size);
    assert_eq!(bound, 4 << 30);
    let maps = words_of(2, blocks, 0) as u64 * 8;
    let old = words_of(2, blocks, records_for(bound)) as u64 * 8;
    let all = words_for(blocks, records_for(bound)) as u64 * 8;
    assert_eq!(maps / MIB, 130, "maps: {maps} bytes");
    assert_eq!((old - maps) / MIB, 16, "records: {} bytes", old - maps);
    let unnoted = words_of(3, blocks, records_for(bound)) as u64 * 8;
    assert_eq!(
        unnoted - old,
        2 * MIB + 16,
        "the hole set: {} bytes",
        unnoted - old
    );
    assert_eq!(all - unnoted, 24, "the imports' note");
    assert!(all - 148 * MIB < 4096, "header: {} bytes", all - 148 * MIB);
}

/// A copy record's epochs are stored before its block. A free slot
/// keeps the epochs of its last use, here [2,4), which hold cut 3; the
/// slot is taken again for block 1, of which cut 3 has its own copy in
/// a lower slot. With the block stored first, a death between the two
/// words leaves a record of block 1 for [2,4), and cut 3 reads the newer
/// copy. A death at each store of the 17 steps (the review of #98, S4).
#[test]
fn a_death_between_a_records_two_words() {
    let mut steps = UPLOADED_FIRST.to_vec();
    steps.extend([
        // Cut 2 (being uploaded) changes blocks 0 and 1.
        Step::Write(0, 1),
        Step::Write(1, 1),
        Step::Cut,
        Step::Flushed,
        // Cut 3 (waits) changes block 1 alone: slot 0 = (1, [2,3)).
        Step::Write(1, 1),
        Step::Cut,
        Step::Flushed,
        // Epoch 4: slot 1 = (1, [3,4)), cut 3's own copy; slot 2 = (0, [2,4)), cut 2's.
        Step::Write(1, 1),
        Step::Write(0, 1),
        // Cut 2 goes: slots 2 and 0 are freed, slot 2 with epochs that hold cut 3.
        Step::Release,
        // Cut 4 (waits) holds blocks 0 and 1.
        Step::Cut,
        Step::Flushed,
        // Epoch 5: block 0's copy takes slot 0, block 1's takes slot 2.
        Step::Write(0, 1),
        Step::Write(1, 1),
    ]);
    let stores = stores_of(&steps, 0, 64);
    assert!(stores > 0);
    for death in 0..stores {
        if let Err(e) = run(&steps, 0, 64, Some(death)) {
            panic!("death at store {death} of {stores}: {e}");
        }
    }
}

/// A cut recorded and not counted is none, whatever comes before the
/// freeze is done again: here a death in cut 3's freeze after the first
/// word of its record, then cut 1 let go before the flush comes again,
/// which frees a lower slot. Where the start leaves the stale record in
/// its slot, the freeze done again takes the lower slot and the count's
/// store makes both records held cuts (the review of #98, S3).
#[test]
fn a_cut_recorded_and_not_counted_is_none() {
    quiet_deaths();
    let bound = 64 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
    let mut state = CutState::begin(region.clone(), SIZE, bound, OWNER, Mutants(0));
    let mut disk = Disk {
        image: vec![0; BLOCKS as usize],
        copies: BTreeMap::new(),
    };
    state.change(0, 1, &mut disk).unwrap();
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    state.change(1, 1, &mut disk).unwrap();
    assert_eq!(state.freeze(&marked(2), true), 2);
    state.flushed(2);
    state.change(2, 1, &mut disk).unwrap();
    // Lost in cut 3's freeze, after the first word of its record.
    region.die_at(1);
    let lost = catch_unwind(AssertUnwindSafe(|| state.freeze(&marked(3), true)));
    assert!(lost.is_err());
    region.revive();
    let mut state = CutState::restore(region.clone(), SIZE, bound, OWNER, Mutants(0)).unwrap();
    // Cut 1 is uploaded before the flush comes again.
    assert!(state.release(1));
    state.change(3, 1, &mut disk).unwrap();
    assert_eq!(state.freeze(&marked(3), true), 3);
    let held: Vec<(u64, Phase)> = state.held().iter().map(|c| (c.number, c.phase)).collect();
    assert_eq!(held, [(2, Phase::Uploading), (3, Phase::Flushing)]);
    assert_eq!(state.map(3), [2, 3]);
}

/// a disk that refuses copies while told to.
struct Refusing {
    disk: Disk,
    refuse: bool,
}

impl Copier for Refusing {
    fn read_image(&mut self, first: u64, buf: &mut [u8]) -> io::Result<()> {
        self.disk.read_image(first, buf)
    }

    fn write_copies(&mut self, first: u32, buf: &[u8]) -> io::Result<()> {
        if self.refuse {
            return Err(io::Error::other("no space left"));
        }
        self.disk.write_copies(first, buf)
    }
}

const REFUSING_BOUND: u64 = 64 * BLOCK_SIZE;

/// cut 1 was let go as uploaded; cut 2 is being uploaded (block
/// 20), cut 3 waits (blocks 30 to 32), cut 4's flush is under way
/// (block 40), and block 50 is in the open map.
fn three_held(region: &MemRegion) -> (CutState<MemRegion>, Refusing) {
    let mut state = CutState::begin(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0));
    let mut io = Refusing {
        disk: Disk {
            image: vec![0; BLOCKS as usize],
            copies: BTreeMap::new(),
        },
        refuse: false,
    };
    state.change(10, 1, &mut io).expect("the change");
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    assert!(state.release(1));
    state.change(20, 1, &mut io).expect("the change");
    assert_eq!(state.freeze(&marked(2), true), 2);
    state.flushed(2);
    state.change(30, 3, &mut io).expect("the change");
    // Two more blocks in other words of the map, so that cut 3's map
    // weighs more than the open map that takes it.
    state.change(100, 1, &mut io).expect("the change");
    state.change(170, 1, &mut io).expect("the change");
    assert_eq!(state.freeze(&marked(3), true), 3);
    state.flushed(3);
    state.change(40, 1, &mut io).expect("the change");
    assert_eq!(state.freeze(&marked(4), true), 4);
    state.change(50, 1, &mut io).expect("the change");
    let held: Vec<(u64, Phase)> = state.held().iter().map(|c| (c.number, c.phase)).collect();
    assert_eq!(
        held,
        [
            (2, Phase::Uploading),
            (3, Phase::Waiting),
            (4, Phase::Flushing)
        ]
    );
    (state, io)
}

#[test]
fn a_refused_copy_lets_go_the_cut_that_reads_it_and_every_newer_one() {
    let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
    let (mut state, mut io) = three_held(&region);
    io.refuse = true;
    // Block 32 is in cut 3's map; block 33 has not changed before.
    state.change(32, 2, &mut io).expect("the change goes on");
    let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
    assert_eq!(
        held,
        [2],
        "cut 3 read block 32, and cut 4 would once it took cut 3's map"
    );
    io.refuse = false;
    let five = state.freeze(&marked(5), true);
    let map = state.map(five);
    for block in [30, 31, 32, 33, 40, 50, 100, 170] {
        assert!(
            map.contains(&block),
            "cut {five} lacks block {block}: {map:?}"
        );
    }
}

#[test]
fn a_death_while_a_refused_copy_lets_cuts_go() {
    quiet_deaths();
    let mut deaths = 0;
    for death in 0u64.. {
        let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
        let (mut state, mut io) = three_held(&region);
        io.refuse = true;
        region.die_at(death);
        let done = catch_unwind(AssertUnwindSafe(|| state.change(32, 2, &mut io)));
        region.revive();
        match done {
            Ok(_) => break,
            Err(payload) => {
                if payload.downcast_ref::<Lost>().is_none() {
                    std::panic::resume_unwind(payload);
                }
            }
        }
        deaths += 1;
        drop(state);
        let mut state = CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state");
        let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
        // The map never skips a cut.
        if held.contains(&4) && !held.contains(&3) {
            let map = state.map(4);
            assert!(
                map.contains(&30),
                "a death at store {death}: cut 4 is held without cut 3 and lacks its blocks: held {held:?}, cut 4's map {map:?}"
            );
        }
        // The write comes again, with copies still refused.
        state.change(32, 2, &mut io).expect("the change goes on");
        let next = state.freeze(&marked(9), true);
        let mut all = BTreeSet::new();
        for cut in state.held() {
            if cut.number > 2 {
                all.extend(state.map(cut.number));
            }
        }
        for block in [30, 31, 32, 33, 40, 50, 100, 170] {
            assert!(
                all.contains(&block),
                "a death at store {death}: block {block} is in no cut after cut 2 (the next is {next}): {all:?}"
            );
        }
    }
    assert!(deaths > 0);
}

#[test]
fn a_refused_copy_for_the_oldest_cut_leaves_the_next_cut_its_lo() {
    let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
    let (mut state, mut io) = three_held(&region);
    io.refuse = true;
    // Block 20 is in cut 2's map alone: cut 2 reads it, and every cut goes.
    state.change(20, 1, &mut io).expect("the change goes on");
    let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
    assert!(held.is_empty(), "{held:?}");
    io.refuse = false;
    let five = state.freeze(&marked(5), true);
    let cut = state.held()[0];
    let map = state.map(five);
    assert_eq!(
        cut.lo, 1,
        "cut {five} holds the changes since cut 1, the last let go as uploaded"
    );
    for block in [20, 30, 31, 32, 40, 50, 100, 170] {
        assert!(
            map.contains(&block),
            "cut {five} lacks block {block}: {map:?}"
        );
    }
}

/// The cuts a refused copy lets go give their discards to the open map,
/// masked by the blocks it changed (M4.2): cut 3 discarded blocks 35 and
/// 199 (a word where no block changed), and block 35 was written again
/// in the open epoch; cut 5 holds 199 as discarded and not 35.
fn refused_copy_gives_discards(more: u32) -> Vec<u64> {
    let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
    let mut state = CutState::begin(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0));
    state.plant_more(MoreMutants(more));
    let mut io = Refusing {
        disk: Disk {
            image: vec![0; BLOCKS as usize],
            copies: BTreeMap::new(),
        },
        refuse: false,
    };
    state.change(10, 1, &mut io).expect("the change");
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    assert!(state.release(1));
    state.change(20, 1, &mut io).expect("the change");
    assert_eq!(state.freeze(&marked(2), true), 2);
    state.flushed(2);
    state.change(30, 3, &mut io).expect("the change");
    assert_eq!(state.discard(35, 1), 1);
    assert_eq!(state.discard(199, 1), 1);
    assert_eq!(state.freeze(&marked(3), true), 3);
    state.flushed(3);
    state.change(40, 1, &mut io).expect("the change");
    assert_eq!(state.freeze(&marked(4), true), 4);
    state.change(35, 1, &mut io).expect("the change");
    assert_eq!(state.discarded(3), [35, 199]);
    io.refuse = true;
    state.change(32, 2, &mut io).expect("the change goes on");
    let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
    assert_eq!(held, [2]);
    io.refuse = false;
    let five = state.freeze(&marked(5), true);
    state.discarded(five)
}

#[test]
fn a_refused_copy_gives_the_discards_of_the_cuts_it_lets_go() {
    assert_eq!(refused_copy_gives_discards(0), [199]);
    assert_eq!(
        refused_copy_gives_discards(MoreMutants::GIVE_NO_MASK),
        [35, 199]
    );
    assert_eq!(
        refused_copy_gives_discards(MoreMutants::D_BY_C_SUMMARY),
        Vec::<u64>::new()
    );
}

/// Every cut let go at once (a mismatch, or a rewind) takes every
/// discard with it: the open map's too, which a whole mark makes
/// pointless (M4.2). Under the defect `REWIND_KEEPS_D` they stay.
#[test]
fn abandoning_every_cut_clears_every_discard() {
    for (more, kept) in [(0, false), (MoreMutants::REWIND_KEEPS_D, true)] {
        let mut steps = UPLOADED_FIRST.to_vec();
        steps.extend([
            Step::Discard(62, 3),
            Step::Cut,
            Step::Flushed,
            Step::Discard(190, 1),
            Step::Mismatch,
        ]);
        let world = run_with(false, &steps, 0, more, 64, None).expect("the run");
        assert_eq!(world.state.holds_discards(), kept, "planted {more:#x}");
    }
}

/// A refused copy in a write over several blocks gives back all the
/// room of the cuts that went: their copies, and the slot of the copy
/// that failed. Cut 3 has a copy (block 31 changes again after cut 4's
/// instant); the write over blocks 30 to 33 is refused at block 30,
/// which cut 3's map holds with no copy yet. Cuts 3 and 4 go, each
/// counted once, no byte stays copied, the next cut holds every block
/// the cuts that went had counted, and the copies made for it count
/// from nothing. From the review of #100 (`refused_copy_figures.py`):
/// with the copies of the cuts that went kept until a cut is next let
/// go, or with the failed copy's slot not given back, the copied bytes
/// stay above 0.
#[test]
fn a_refused_copy_gives_back_the_room_of_the_cuts_that_went() {
    let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
    let (mut state, mut io) = three_held(&region);
    state.change(31, 1, &mut io).expect("the change");
    let before = state.figures();
    assert!(before.copied > 0, "cut 3 holds a copy of block 31");
    io.refuse = true;
    state.change(30, 4, &mut io).expect("the write goes on");
    io.refuse = false;
    let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
    let after = state.figures();
    assert_eq!(held, [2]);
    assert_eq!(
        after.abandoned,
        before.abandoned + 2,
        "cuts 3 and 4 went, once each"
    );
    assert_eq!(
        after.copied, 0,
        "cut 2 has no copy, and the cuts that had one are gone"
    );
    let five = state.freeze(&marked(5), true);
    let map = state.map(five);
    for block in [30, 31, 32, 33, 40, 50, 100, 170] {
        assert!(
            map.contains(&block),
            "cut {five} lacks block {block}: {map:?}"
        );
    }
    state.flushed(five);
    let mut made = 0;
    for block in [30, 31, 32, 33, 40, 50, 100, 170] {
        state.change(block, 1, &mut io).expect("the change");
        made += 1;
    }
    let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
    assert_eq!(held, [2, five]);
    assert_eq!(state.figures().copied, made * BLOCK_SIZE);
}

const BEGIN_BOUND: u64 = 64 * BLOCK_SIZE;

/// A daemon lost at any store of [`CutState::begin`] leaves no state
/// that the next start takes up with a block missing: either the state
/// is not read, or its first cut counts the whole volume as changed, as
/// a state begun does. Over an empty region, and over one that holds
/// another boot's state with a cut held; the next start is the same
/// owner, with the same token, which is the most a start can share
/// with the one lost. From the review of #100 (`begin_death.py`): with
/// the magic stored first, a death before the word that counts the
/// whole volume leaves a state whose first cut counts no block.
#[test]
fn a_daemon_lost_inside_begin_leaves_no_state_half_begun() {
    quiet_deaths();
    let other = Owner {
        boot: [0x77; 16],
        ..OWNER
    };
    for held_before in [false, true] {
        let mut deaths = 0;
        for death in 0u64.. {
            let region = MemRegion::new(words_for(BLOCKS, records_for(BEGIN_BOUND)));
            if held_before {
                let mut old = CutState::begin(region.clone(), SIZE, BEGIN_BOUND, other, Mutants(0));
                let n = old.freeze(&marked(1), true);
                old.flushed(n);
            }
            region.die_at(death);
            let done = catch_unwind(AssertUnwindSafe(|| {
                drop(CutState::begin(
                    region.clone(),
                    SIZE,
                    BEGIN_BOUND,
                    OWNER,
                    Mutants(0),
                ));
            }));
            region.revive();
            match done {
                Ok(()) => break,
                Err(payload) => {
                    if payload.downcast_ref::<Lost>().is_none() {
                        std::panic::resume_unwind(payload);
                    }
                }
            }
            deaths += 1;
            let Ok(mut state) =
                CutState::restore(region.clone(), SIZE, BEGIN_BOUND, OWNER, Mutants(0))
            else {
                continue;
            };
            let first = state.freeze(&marked(2), true);
            let counted = state.map(first).len() as u64;
            assert_eq!(
                counted, BLOCKS,
                "a death at store {death} of begin (a state held before: {held_before}): the next \
                 start reads the state, and its first cut counts {counted} of {BLOCKS} blocks"
            );
        }
        assert!(deaths > 0);
    }
}

/// A disk that refuses the first copy asked of it, and makes the rest.
struct RefusingFirst {
    disk: Disk,
    refused: bool,
}

impl Copier for RefusingFirst {
    fn read_image(&mut self, first: u64, buf: &mut [u8]) -> io::Result<()> {
        self.disk.read_image(first, buf)
    }

    fn write_copies(&mut self, first: u32, buf: &[u8]) -> io::Result<()> {
        if !self.refused {
            self.refused = true;
            return Err(io::Error::other("no space left"));
        }
        self.disk.write_copies(first, buf)
    }
}

/// Once a refused copy has let every cut go, the rest of the write
/// copies nothing: the held cuts are read again after the cuts went.
/// The first cut of a state counts the whole volume as changed, so it
/// reads every block in no map, and a refused copy of such a block
/// lets every cut go. From the review of #100 (its plant A9, which
/// none of its tests noticed): with the held cuts not read again, the
/// write's other blocks are copied for a cut that is gone.
#[test]
fn a_refused_copy_that_lets_every_cut_go_copies_nothing_more() {
    let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
    let mut state = CutState::begin(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0));
    let mut io = RefusingFirst {
        disk: Disk {
            image: vec![0; BLOCKS as usize],
            copies: BTreeMap::new(),
        },
        refused: false,
    };
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    state.change(5, 3, &mut io).expect("the write goes on");
    assert!(io.refused, "block 5's copy was asked and refused");
    let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
    assert!(held.is_empty(), "{held:?}");
    assert_eq!(
        state.figures().copied,
        0,
        "blocks 6 and 7 were copied for a cut that is gone"
    );
    assert!(io.disk.copies.is_empty(), "{:?}", io.disk.copies.keys());
}

/// Calls that each moved a run, as `(first, blocks)`.
type Runs<T> = Vec<(T, usize)>;

/// A disk that counts the reads of the image and the writes of the
/// copies.
struct Counting {
    disk: Disk,
    reads: Runs<u64>,
    writes: Runs<u32>,
}

impl Counting {
    fn new(blocks: u64) -> Self {
        Counting {
            disk: Disk {
                image: (0..blocks).map(|b| 1000 + b).collect(),
                copies: BTreeMap::new(),
            },
            reads: Vec::new(),
            writes: Vec::new(),
        }
    }

    /// The I/O since the last call, and none after it.
    fn taken(&mut self) -> (Runs<u64>, Runs<u32>) {
        (
            std::mem::take(&mut self.reads),
            std::mem::take(&mut self.writes),
        )
    }
}

impl Copier for Counting {
    fn read_image(&mut self, first: u64, buf: &mut [u8]) -> io::Result<()> {
        self.reads.push((first, buf.len() / BLOCK_SIZE as usize));
        self.disk.read_image(first, buf)
    }

    fn write_copies(&mut self, first: u32, buf: &[u8]) -> io::Result<()> {
        self.writes.push((first, buf.len() / BLOCK_SIZE as usize));
        self.disk.write_copies(first, buf)
    }
}

/// A change copies the blocks a held cut reads in runs (M2.2d): one read
/// of the image and one write of the copies file for each run of blocks
/// that are consecutive and go to consecutive slots, not one of each a
/// block (M2.2c). Cut 1 counts the whole volume (the state is new), so
/// it reads every block.
///
/// - A change of 32 blocks is one run.
/// - A change with a block of the open map in its middle is two: that
///   block changed already since cut 1's instant.
/// - A change of 300 blocks is planned 256 at a time, the most one read
///   or one write moves (1 MiB).
/// - After cut 1 is let go its slots are free again, in the order its
///   records were freed. A change for cut 2 takes 32 of them, and they
///   are given in the order of their blocks: one run, not 32.
///
/// Each held cut reads every block of these as it was at its instant.
#[test]
fn a_change_copies_each_run_in_one_read_and_one_write() {
    const MANY: u64 = 600;
    let size = MANY * BLOCK_SIZE;
    let bound = MANY * BLOCK_SIZE;
    let region = MemRegion::new(words_for(MANY, records_for(bound)));
    let mut state = CutState::begin(region, size, bound, OWNER, Mutants(0));
    let mut io = Counting::new(MANY);
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    let reads = |state: &CutState<MemRegion>, io: &Counting, number: u64, blocks: &[u64]| {
        for &block in blocks {
            let content = match state.read(number, block) {
                Some(Read::Copy(slot)) => io.disk.copies.get(&slot).copied(),
                other => panic!("cut {number}, block {block}: {other:?}"),
            };
            assert_eq!(content, Some(1000 + block), "cut {number}, block {block}");
        }
    };

    state.change(0, 32, &mut io).expect("the change");
    assert_eq!(io.taken(), (vec![(0, 32)], vec![(0, 32)]));

    state.change(50, 1, &mut io).expect("the change");
    assert_eq!(io.taken(), (vec![(50, 1)], vec![(32, 1)]));
    state.change(45, 10, &mut io).expect("the change");
    assert_eq!(
        io.taken(),
        (vec![(45, 5), (51, 4)], vec![(33, 5), (38, 4)]),
        "block 50 is in the open map"
    );

    state.change(100, 300, &mut io).expect("the change");
    assert_eq!(
        io.taken(),
        (vec![(100, 256), (356, 44)], vec![(42, 256), (298, 44)])
    );
    let changed: Vec<u64> = (0..32).chain(45..55).chain(100..400).collect();
    reads(&state, &io, 1, &changed);

    assert!(state.release(1));
    assert_eq!(state.figures().copied, 0, "cut 1's copies are freed");
    assert_eq!(state.freeze(&marked(2), true), 2);
    state.flushed(2);
    state.change(0, 32, &mut io).expect("the change");
    let (read, written) = io.taken();
    assert_eq!(read, [(0, 32)]);
    assert_eq!(written.len(), 1, "the slots of one run: {written:?}");
    reads(&state, &io, 2, &(0..32).collect::<Vec<_>>());
}

/// A refused run stops a change's copies there (M2.2d): nothing after it
/// is read or written, and the change goes on from the next block,
/// planned again under the cuts still held. Cut 1 counts the whole
/// volume (the state is new) and reads every block. Block 6 is copied
/// first, so it is in the open map, and blocks 5 and 7 are two runs.
/// The first is refused, and cut 1 goes with block 6's copy; block 7's
/// copy, for a cut that is gone, is never written.
#[test]
fn a_refused_run_stops_the_copies_after_it() {
    let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
    let mut state = CutState::begin(region, SIZE, REFUSING_BOUND, OWNER, Mutants(0));
    let mut io = RefusingFirst {
        disk: Disk {
            image: vec![0; BLOCKS as usize],
            copies: BTreeMap::new(),
        },
        // The first refusal is to come later.
        refused: true,
    };
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    state.change(6, 1, &mut io).expect("the change");
    let slots: Vec<u32> = io.disk.copies.keys().copied().collect();
    assert_eq!(slots.len(), 1, "block 6's copy");
    io.refused = false;
    state.change(5, 3, &mut io).expect("the write goes on");
    assert!(io.refused, "block 5's copy was asked and refused");
    assert!(state.held().is_empty(), "{:?}", state.held());
    assert_eq!(state.figures().copied, 0);
    assert_eq!(
        io.disk.copies.keys().copied().collect::<Vec<_>>(),
        slots,
        "block 7 was copied for a cut that is gone"
    );
}

/// A disk that fails the `nth` write of copies, once.
struct FailingNth {
    disk: Disk,
    nth: u64,
    writes: u64,
}

impl Copier for FailingNth {
    fn read_image(&mut self, first: u64, buf: &mut [u8]) -> io::Result<()> {
        self.disk.read_image(first, buf)
    }

    fn write_copies(&mut self, first: u32, buf: &[u8]) -> io::Result<()> {
        self.writes += 1;
        if self.writes == self.nth {
            return Err(io::Error::other("no space left"));
        }
        self.disk.write_copies(first, buf)
    }
}

/// A run that fails in the middle of a change, with an older cut that
/// stays (G1 of the review of #107; its scenarios). On `three_held`,
/// the second write of copies fails:
///
/// - **X**, blocks 20 to 40. The runs are block 20 for cut 2, blocks 30
///   to 32 for cut 3, and block 40 for cut 4. Cuts 3 and 4 go. Cut 2
///   stays: it reads block 20 from the copy made before the failure,
///   and the next cut's map holds every block of the change, those
///   before the failed run included.
/// - **Y**, blocks 30 to 170. The runs are blocks 30 to 32 for cut 3,
///   block 40 for cut 4, then blocks 100 and 170 for cut 3. Cut 4 goes
///   alone. Cut 3 stays: it reads 100 and 170 from copies made when the
///   rest is planned again, not from the slots planned for them before
///   the failure, which were never written.
#[test]
fn a_failed_run_in_the_middle_of_a_change_keeps_what_an_older_cut_reads() {
    for (name, first, count, cut, blocks, held) in [
        ("X", 20u64, 21u64, 2u64, vec![20u64], vec![2u64]),
        ("Y", 30, 141, 3, vec![30, 31, 32, 100, 170], vec![2, 3]),
    ] {
        let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
        let (mut state, io) = three_held(&region);
        let mut io = FailingNth {
            disk: io.disk,
            nth: 2,
            writes: 0,
        };
        for block in 0..BLOCKS {
            io.disk.image[block as usize] = 1000 + block;
        }
        state
            .change(first, count, &mut io)
            .expect("the change goes on");
        // The change's own writes.
        for block in first..first + count {
            io.disk.image[block as usize] = 9000 + block;
        }
        let now: Vec<u64> = state.held().iter().map(|c| c.number).collect();
        assert_eq!(now, held, "{name}");
        for &block in &blocks {
            let content = match state.read(cut, block) {
                Some(Read::Copy(slot)) => io.disk.copies.get(&slot).copied(),
                Some(Read::Image) => Some(io.disk.image[block as usize]),
                other => panic!("{name}: cut {cut}, block {block}: {other:?}"),
            };
            assert_eq!(
                content,
                Some(1000 + block),
                "{name}: cut {cut}, block {block}"
            );
        }
        let next = state.freeze(&marked(5), true);
        let map = state.map(next);
        let lacks: Vec<u64> = (first..first + count)
            .filter(|block| !map.contains(block))
            .collect();
        assert!(
            lacks.is_empty(),
            "{name}: the next cut's map lacks {lacks:?}"
        );
    }
}

/// A cut replaced before its upload is counted, in both ways a newer cut
/// takes its map: the cut that waits when a newer cut's flush completes,
/// and a cut whose flush is still under way at the next instant. A
/// release, and a flush with none waiting, replace nothing.
#[test]
fn the_cuts_replaced_before_their_upload_are_counted() {
    let bound = 64 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
    let mut state = CutState::begin(region, SIZE, bound, OWNER, Mutants(0));
    let replaced = |state: &CutState<MemRegion>| state.figures().replaced;
    // Cut 1 is uploaded; cut 2 waits; cut 3's flush completes and
    // replaces it.
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    assert_eq!(state.freeze(&marked(2), true), 2);
    state.flushed(2);
    assert_eq!(replaced(&state), 0, "nothing waited");
    assert_eq!(state.freeze(&marked(3), true), 3);
    assert_eq!(replaced(&state), 0, "nothing replaced at the instant");
    state.flushed(3);
    assert_eq!(replaced(&state), 1, "cut 2 replaced by cut 3");
    let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
    assert_eq!(held, [1, 3]);
    // Cut 4's flush is under way at cut 5's instant: cut 5 takes its
    // map.
    assert_eq!(state.freeze(&marked(4), true), 4);
    assert_eq!(state.freeze(&marked(5), true), 5);
    assert_eq!(replaced(&state), 2, "cut 4 replaced by cut 5");
    let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
    assert_eq!(held, [1, 3, 5]);
    // Releases let cuts go, uploaded; cut 5's flush completes while cut 3
    // is being uploaded, and none waits: no replacement.
    assert!(state.release(1));
    state.flushed(5);
    assert!(state.release(3));
    assert!(state.release(5));
    assert_eq!(replaced(&state), 2);
    let figures = state.figures();
    assert_eq!((figures.held, figures.abandoned), (0, 0));
}

/// A cut abandoned at the bound while a change is planned takes with it
/// the copies planned for it (M2.2d), as M2.2c freed their records with
/// the cut: no copy stays that no held cut reads. Cut 1, the whole
/// volume, is the only cut held, and the bound is three blocks. Blocks
/// 0 and 1 are copied; then a change of blocks 2 and 3 plans block 2's
/// copy, the third, and block 3's would pass the bound. Cut 1 goes, and
/// gives its map to the open map, so no cut reads block 2 either.
#[test]
fn a_cut_abandoned_while_a_change_is_planned_takes_its_planned_copies() {
    let bound = 3 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
    let mut state = CutState::begin(region, SIZE, bound, OWNER, Mutants(0));
    let mut io = Counting::new(BLOCKS);
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    state.change(0, 2, &mut io).expect("the change");
    assert_eq!(state.figures().copied, 2 * BLOCK_SIZE);
    io.taken();
    state.change(2, 2, &mut io).expect("the change");
    assert!(state.held().is_empty(), "cut 1 is abandoned at the bound");
    assert_eq!(state.figures().abandoned, 1);
    assert_eq!(state.figures().copied, 0, "a copy no cut reads stays");
    assert_eq!(io.taken(), (vec![], vec![]), "a copy for no cut was made");
}

/// Two starts in a row after a daemon lost at any store of a change that
/// abandons a cut at the bound count it once: the first start counts the
/// cut whose abandoning a death interrupted and clears the entry in one
/// store, so the second finds nothing to count. Cut 1 counts the whole
/// volume, the bound is two blocks, and the third copy abandons it.
/// From the review of #98 (`second_start.py`): with the entry left in
/// the word when its cut is counted, the second start counts it again.
#[test]
fn a_second_start_after_a_death_in_an_abandoning_counts_the_cut_once() {
    quiet_deaths();
    let bound = 2 * BLOCK_SIZE;
    let mut deaths = 0;
    for death in 0u64.. {
        let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
        let mut state = CutState::begin(region.clone(), SIZE, bound, OWNER, Mutants(0));
        let mut disk = Disk {
            image: vec![0; BLOCKS as usize],
            copies: BTreeMap::new(),
        };
        state.change(0, 1, &mut disk).expect("the change");
        assert_eq!(state.freeze(&marked(1), true), 1);
        state.flushed(1);
        state.change(1, 1, &mut disk).expect("the change");
        state.change(2, 1, &mut disk).expect("the change");
        assert_eq!(state.figures().abandoned, 0);
        region.die_at(death);
        let done = catch_unwind(AssertUnwindSafe(|| state.change(3, 1, &mut disk)));
        region.revive();
        match done {
            Ok(result) => {
                result.expect("the change");
                assert_eq!(state.figures().abandoned, 1);
                break;
            }
            Err(payload) => {
                if payload.downcast_ref::<Lost>().is_none() {
                    std::panic::resume_unwind(payload);
                }
            }
        }
        deaths += 1;
        drop(state);
        let start = || {
            CutState::restore(region.clone(), SIZE, bound, OWNER, Mutants(0))
                .map_err(|(e, _)| e)
                .expect("the state")
        };
        let first = start();
        let (held, once) = (first.held().len() as u64, first.figures().abandoned);
        drop(first);
        let twice = start().figures().abandoned;
        assert_eq!(
            once, twice,
            "a death at store {death}: the first start counts {once} abandoned, the second {twice}"
        );
        assert_eq!(
            once + held,
            1,
            "a death at store {death}: cut 1 is held or counted"
        );
    }
    assert!(deaths > 0);
}

/// The row in object storage is not what the held cuts were made
/// against (M2.4, the uploader's check): every held cut is abandoned
/// and counted once, their copies go with them, and the next cut holds
/// the whole volume; the cut after it holds only its own changes.
#[test]
fn a_mismatch_abandons_every_held_cut_and_the_next_cut_holds_the_whole_volume() {
    let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
    let (mut state, mut io) = three_held(&region);
    // Block 20 is in cut 2's map: cut 2 reads it from a copy now.
    state.change(20, 1, &mut io).expect("the change");
    let before = state.figures();
    assert!(before.copied > 0);
    assert!(!state.is_whole_cut(2), "cut 2 holds its own changes");
    assert_eq!(state.abandon_all(), [2, 3, 4]);
    assert!(state.held().is_empty());
    let after = state.figures();
    assert_eq!(after.abandoned, before.abandoned + 3, "each counted once");
    assert_eq!(after.copied, 0, "the copies go with the cuts");
    state.change(60, 1, &mut io).expect("the change");
    let five = state.freeze(&marked(5), true);
    assert!(state.is_whole_cut(five));
    assert_eq!(state.map(five), (0..BLOCKS).collect::<Vec<_>>());
    state.flushed(five);
    assert!(state.release(five));
    state.change(61, 1, &mut io).expect("the change");
    let six = state.freeze(&marked(6), true);
    assert!(!state.is_whole_cut(six));
    assert_eq!(state.map(six), [61], "the cut after holds its own changes");
}

/// The same with no cut held: nothing is counted, and the next cut
/// holds the whole volume.
#[test]
fn a_mismatch_with_no_cut_held_makes_the_next_cut_whole() {
    let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
    let mut state = CutState::begin(region, SIZE, REFUSING_BOUND, OWNER, Mutants(0));
    let mut disk = Disk {
        image: vec![0; BLOCKS as usize],
        copies: BTreeMap::new(),
    };
    state.change(3, 1, &mut disk).expect("the change");
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    assert!(state.release(1));
    state.change(4, 1, &mut disk).expect("the change");
    assert!(state.abandon_all().is_empty());
    assert_eq!(state.figures().abandoned, 0);
    let two = state.freeze(&marked(2), true);
    assert!(state.is_whole_cut(two));
    assert_eq!(state.map(two), (0..BLOCKS).collect::<Vec<_>>());
}

/// A death at any store while a mismatch abandons the held cuts, with
/// `flushing` whether the newest's flush is under way: the start after
/// it holds the newest of them, none skipped, the oldest being
/// uploaded; the abandoning done again (the uploader checks again
/// before any upload) leaves none held and the next cut whole. Each cut
/// is counted once in all, but one: where the death left cut 3 waiting
/// and cut 4 flushing, the start gives cut 4 cut 3's place, as every
/// start does (it takes the sync as the flush), and cut 3 is not
/// counted (review of M2.4b-1, N2). At each death each held cut, read
/// as the region is, is listed in slices as its map lists it.
fn deaths_while_a_mismatch_abandons(flushing: bool) -> u64 {
    quiet_deaths();
    let mut deaths = 0;
    for death in 0u64.. {
        let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
        let (mut state, _io) = three_held(&region);
        if !flushing {
            // Cut 4 takes cut 3's map and waits.
            state.flushed(4);
        }
        let numbers: Vec<u64> = state.held().iter().map(|c| c.number).collect();
        let before = state.figures().abandoned;
        region.die_at(death);
        let done = catch_unwind(AssertUnwindSafe(|| state.abandon_all()));
        region.revive();
        match done {
            Ok(abandoned) => {
                assert_eq!(abandoned, numbers);
                assert_eq!(state.figures().abandoned - before, numbers.len() as u64);
                break;
            }
            Err(payload) => {
                if payload.downcast_ref::<Lost>().is_none() {
                    std::panic::resume_unwind(payload);
                }
            }
        }
        deaths += 1;
        drop(state);
        let at_death = CutState::view(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state as the death left it");
        let phases: Vec<(u64, Phase)> = at_death
            .held()
            .iter()
            .map(|c| (c.number, c.phase))
            .collect();
        let case = format!("flushing {flushing}, a death at store {death}: held {phases:?}");
        for &(number, _) in &phases {
            assert_listed_in_slices(&at_death, number, &case);
        }
        let merges =
            phases.contains(&(3, Phase::Waiting)) && phases.contains(&(4, Phase::Flushing));
        drop(at_death);
        let mut state = CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state");
        let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
        let case = format!("{case}, after the start {held:?}");
        let cuts: Vec<u64> = numbers
            .iter()
            .copied()
            .filter(|&number| !(merges && number == 3))
            .collect();
        assert!(cuts.ends_with(&held), "{case}");
        if let Some(oldest) = state.held().first() {
            assert_eq!(oldest.phase, Phase::Uploading, "{case}");
        }
        let counted = state.figures().abandoned - before;
        assert_eq!(
            counted + held.len() as u64,
            cuts.len() as u64,
            "{case}: each cut held or counted"
        );
        assert_eq!(state.abandon_all(), held, "{case}");
        let counted = state.figures().abandoned - before;
        assert_eq!(counted, cuts.len() as u64, "{case}: each cut counted once");
        let next = state.freeze(&marked(9), true);
        assert!(state.is_whole_cut(next), "{case}");
        assert_eq!(state.map(next), (0..BLOCKS).collect::<Vec<_>>(), "{case}");
    }
    deaths
}

#[test]
fn a_death_while_a_mismatch_abandons_the_held_cuts() {
    for flushing in [false, true] {
        let deaths = deaths_while_a_mismatch_abandons(flushing);
        assert!(deaths > 3, "flushing {flushing}: {deaths} deaths");
    }
}

/// The bound in force is the one that a start gives, up to the room for
/// records that the region was made with (P48 of
/// `docs/fip-0001-stage2-model.md`; CS187 of FIP-0001's list of defects).
#[test]
fn the_bound_in_force_is_no_more_than_the_room_for_records() {
    let made = 4 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(BLOCKS, records_for(made)));
    let state = CutState::begin(region.clone(), SIZE, made, OWNER, Mutants(0));
    assert_eq!(state.figures().bound, made);
    drop(state);
    for (given, bound) in [
        (3 * BLOCK_SIZE, 3 * BLOCK_SIZE),
        (16 * BLOCK_SIZE, made),
        (u64::MAX, made),
    ] {
        let state = CutState::view(region.clone(), SIZE, given, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state that was begun");
        assert_eq!(state.figures().bound, bound, "given {given}");
    }
}

/// [`CutState::changed_after`] names the words of the open map and of every
/// newer held cut's, and no other: of both parts of a map too, which a death
/// at any store of a giving up can leave (P62 of
/// `docs/fip-0001-stage2-model.md`; CS272 of FIP-0001's list of defects).
/// The heir is the next cut, and then the open map.
#[test]
fn the_words_changed_after_a_cut_are_of_every_newer_map() {
    quiet_deaths();
    for cuts in [1, 2] {
        let mut deaths = 0;
        for death in 0u64.. {
            let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
            let none: &[(u64, u64)] = &[];
            let mut state = CutState::begin_with(
                region.clone(),
                SIZE,
                REFUSING_BOUND,
                OWNER,
                Mutants(0),
                Some(none),
                None,
            );
            let mut disk = Disk {
                image: vec![0; BLOCKS as usize],
                copies: BTreeMap::new(),
            };
            for number in 1..=cuts {
                state
                    .change(64 * (number - 1), 1, &mut disk)
                    .expect("the change");
                assert_eq!(state.freeze(&marked(number), true), number);
                state.flushed(number);
            }
            state.change(64 * cuts, 1, &mut disk).expect("the change");
            for number in 0..=cuts {
                let newer: Vec<usize> = (number as usize..=cuts as usize).collect();
                assert_eq!(state.changed_after(number), Some(newer), "after {number}");
            }
            region.die_at(death);
            let done = catch_unwind(AssertUnwindSafe(|| state.abandon_uploading(1)));
            region.revive();
            if let Err(payload) = &done {
                assert!(payload.is::<Lost>(), "a panic that is no death");
            }
            drop(state);
            let view = CutState::view(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
                .map_err(|(e, _)| e)
                .expect("the state as it is");
            let every: Vec<usize> = (0..=cuts as usize).collect();
            assert_eq!(
                view.changed_after(0),
                Some(every),
                "{cuts} held, a death at store {death}"
            );
            // The count, and not the word that has the cut's entry too (P40).
            let given_up = view.figures().abandoned;
            assert!(given_up <= 1, "store {death}: {given_up} given up");
            if done.is_ok() {
                break;
            }
            deaths += 1;
        }
        assert!(deaths > 3, "{cuts} held: {deaths} deaths");
    }
}

/// Held cut `number` listed by `map_from` a block at a time, as an
/// upload reads it in slices: what `map` lists.
fn assert_listed_in_slices(state: &CutState<MemRegion>, number: u64, case: &str) {
    let mut listed = Vec::new();
    let mut from = Some(0);
    for _ in 0..=BLOCKS {
        let Some(at) = from else { break };
        let (blocks, next) = state.map_from(number, at, 1).expect("a held cut");
        listed.extend(blocks);
        from = next;
    }
    assert_eq!(
        listed,
        state.map(number),
        "{case}: cut {number} in slices of 1"
    );
}

/// A death at any store while a mismatch abandons the held cuts of a
/// state with nothing uploaded, whose oldest cut holds the whole volume
/// (review of M2.4b-1, G1): the oldest cut the start holds still holds
/// the whole volume, since the uploader uploads a whole cut with no
/// base (Q6) and any other onto the intent map's base, which names
/// none here; and the next cut after the abandoning done again is
/// whole. The whole mark comes after the cuts are gone. The defect,
/// planted by hand: the mark stored first.
#[test]
fn a_death_while_a_mismatch_abandons_leaves_the_oldest_cut_whole() {
    quiet_deaths();
    let mut deaths = 0;
    for death in 0u64.. {
        let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
        let mut state = CutState::begin(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0));
        let mut disk = Disk {
            image: vec![0; BLOCKS as usize],
            copies: BTreeMap::new(),
        };
        for (number, block) in [(1, 10), (2, 20), (3, 30)] {
            state.change(block, 1, &mut disk).expect("the change");
            assert_eq!(state.freeze(&marked(number), true), number);
            if number < 3 {
                state.flushed(number);
            }
        }
        let held: Vec<(u64, Phase)> = state.held().iter().map(|c| (c.number, c.phase)).collect();
        assert_eq!(
            held,
            [
                (1, Phase::Uploading),
                (2, Phase::Waiting),
                (3, Phase::Flushing)
            ]
        );
        assert!(state.is_whole_cut(1));
        region.die_at(death);
        let done = catch_unwind(AssertUnwindSafe(|| state.abandon_all()));
        region.revive();
        match done {
            Ok(abandoned) => {
                assert_eq!(abandoned, [1, 2, 3]);
                break;
            }
            Err(payload) => {
                if payload.downcast_ref::<Lost>().is_none() {
                    std::panic::resume_unwind(payload);
                }
            }
        }
        deaths += 1;
        drop(state);
        let mut state = CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state");
        let held: Vec<u64> = state.held().iter().map(|c| c.number).collect();
        let case = format!("a death at store {death}: held {held:?}");
        if let Some(&oldest) = held.first() {
            assert!(
                state.is_whole_cut(oldest),
                "{case}: cut {oldest}, the oldest held, does not hold the whole volume"
            );
        }
        assert_eq!(state.abandon_all(), held, "{case}");
        let next = state.freeze(&marked(9), true);
        assert!(state.is_whole_cut(next), "{case}");
    }
    assert!(deaths > 3, "{deaths} deaths");
}

/// `map_from` lists what `map` lists from a block on, over a volume
/// whose maps have several words of summary (review of M2.4b-1, G3): a
/// word of summary covers 4096 blocks, and the tests' other volumes have
/// one. From blocks at the edges of words and of words of summary, with
/// several limits; for a whole cut, a cut of its own changes, and a cut
/// that took another's map. The defects, planted by hand: the summary
/// read from its first word whatever block is asked, and the mask put on
/// the summary's first word and not on the word of the block asked.
#[test]
fn a_map_is_listed_from_any_block_over_several_words_of_summary() {
    let blocks: u64 = 3 * 4096 + 100;
    let region = MemRegion::new(words_for(blocks, records_for(REFUSING_BOUND)));
    let mut state = CutState::begin(
        region,
        blocks * BLOCK_SIZE,
        REFUSING_BOUND,
        OWNER,
        Mutants(0),
    );
    let mut disk = Disk {
        image: vec![0; blocks as usize],
        copies: BTreeMap::new(),
    };
    state.change(0, 1, &mut disk).expect("the change");
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    for from in [0, 1, 4095, 4096, 8191, 8192, blocks - 1, blocks, blocks + 5] {
        for limit in [1usize, 3, 64, 5000] {
            let first = from.min(blocks);
            let end = (first + limit as u64).min(blocks);
            assert_eq!(
                state.map_from(1, from, limit),
                Some(((first..end).collect(), (end < blocks).then_some(end))),
                "the whole cut from block {from}, {limit} blocks"
            );
        }
    }
    assert!(state.release(1));
    let own: Vec<u64> = vec![
        0, 63, 64, 65, 4095, 4096, 4097, 8191, 8192, 9000, 12287, 12288, 12387,
    ];
    for &block in &own {
        state.change(block, 1, &mut disk).expect("the change");
    }
    assert_eq!(state.freeze(&marked(2), true), 2);
    state.flushed(2);
    assert!(!state.is_whole_cut(2));
    assert_eq!(state.map(2), own);
    let froms: Vec<u64> = own
        .iter()
        .flat_map(|&block| [block.saturating_sub(1), block, block + 1])
        .chain([
            2,
            100,
            4000,
            5000,
            8000,
            10000,
            12000,
            blocks,
            blocks + 5,
            1 << 40,
        ])
        .collect();
    let listed = |state: &CutState<MemRegion>, number: u64, map: &[u64], limit: usize| {
        for &from in &froms {
            let rest: Vec<u64> = map.iter().copied().filter(|&block| block >= from).collect();
            assert_eq!(
                state.map_from(number, from, limit),
                Some((
                    rest.iter().copied().take(limit).collect(),
                    rest.get(limit).copied()
                )),
                "cut {number} from block {from}, {limit} blocks"
            );
        }
    };
    for limit in [1, 2, 3, 5, 64] {
        listed(&state, 2, &own, limit);
    }
    // Cut 3 takes cut 2's map as the bound lets cut 2 go.
    state.change(5000, 1, &mut disk).expect("the change");
    state.change(64, 1, &mut disk).expect("the change");
    assert_eq!(state.freeze(&marked(3), true), 3);
    state.flushed(3);
    assert!(state.abandon_uploading(2));
    let mut union = own.clone();
    union.push(5000);
    union.sort_unstable();
    assert_eq!(state.map(3), union);
    for limit in [1, 4, 64] {
        listed(&state, 3, &union, limit);
    }
}

/// A death at any store of a release (its commit in object storage has
/// landed, M2.4): the start after it still holds the cut, as the one
/// being uploaded and as it was marked, which the uploader's check
/// finds in the row and releases; or the cut is gone. Either way the
/// cut being uploaded next is made against it.
#[test]
fn a_death_in_a_release_leaves_the_cut_being_uploaded_or_gone() {
    quiet_deaths();
    let mut deaths = 0;
    for death in 0u64.. {
        let region = MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)));
        let (mut state, _io) = three_held(&region);
        region.die_at(death);
        let done = catch_unwind(AssertUnwindSafe(|| state.release(2)));
        region.revive();
        match done {
            Ok(released) => {
                assert!(released);
                break;
            }
            Err(payload) => {
                if payload.downcast_ref::<Lost>().is_none() {
                    std::panic::resume_unwind(payload);
                }
            }
        }
        deaths += 1;
        drop(state);
        let mut state = CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state");
        if let Some(two) = state.held().into_iter().find(|c| c.number == 2) {
            assert_eq!(
                (two.phase, two.state),
                (Phase::Uploading, marked(2)),
                "a death at store {death}"
            );
            assert!(state.release(2), "a death at store {death}");
        }
        let next = state.held().first().map(|c| (c.phase, c.lo));
        assert_eq!(
            next,
            Some((Phase::Uploading, 2)),
            "a death at store {death}: the next cut is made against cut 2"
        );
    }
    assert!(deaths > 0);
}

// ---- the image's holes (M2.4e) ----

/// A world with holes that holds cut 1, the whole volume, flushed: the
/// one being uploaded.
fn whole_cut_held(bound_blocks: u64) -> World {
    run_in(true, &[Step::Cut, Step::Flushed], 0, bound_blocks, None).expect("runs")
}

/// A write into a hole under a held cut that holds the whole volume
/// makes no copy, and the cut reads zeros there; a write into a chunk
/// of data copies, as before M2.4e, and so does a write into a hole
/// where the state has no hole set.
#[test]
fn a_write_into_a_hole_under_a_held_whole_cut_makes_no_copy() {
    let mut world = whole_cut_held(64);
    assert_eq!(world.state.figures().holes, Holes::Held);
    world.step(Step::Write(0, 2)).expect("written");
    world.step(Step::Write(33, 1)).expect("written");
    assert_eq!(world.state.figures().copied, 0, "copies for holes");
    for block in [0, 1, 33] {
        assert_eq!(
            world.state.read(1, block),
            Some(Read::Zero),
            "block {block}"
        );
    }
    world.step(Step::Write(64, 1)).expect("written");
    assert_eq!(world.state.figures().copied, BLOCK_SIZE, "a copy for data");
    assert!(matches!(world.state.read(1, 64), Some(Read::Copy(_))));
    // Zeros that the set does not name, in a chunk of data, are copied.
    world.step(Step::Write(PART_HOLE.0, 1)).expect("written");
    assert_eq!(world.state.figures().copied, 2 * BLOCK_SIZE);

    let mut world = run_in(false, &[Step::Cut, Step::Flushed], 0, 64, None).expect("runs");
    assert_eq!(world.state.figures().holes, Holes::None);
    world.step(Step::Write(0, 1)).expect("written");
    assert_eq!(world.state.figures().copied, BLOCK_SIZE, "no set, a copy");
}

/// A write into a hole before the cut's instant is in the cut's map
/// and reads as written; the rest of its chunk, which nothing wrote,
/// reads as zeros. The cut that follows reads the block from the image
/// it is uploaded onto.
#[test]
fn a_write_into_a_hole_before_the_instant_reads_as_written() {
    let steps = [Step::Write(1, 1), Step::Cut, Step::Flushed];
    let world = run_in(true, &steps, 0, 64, None).expect("runs");
    assert_eq!(world.state.read(1, 1), Some(Read::Image));
    assert_eq!(world.disk.image[1], 1, "the write's content");
    for block in [0, 2, 15] {
        assert_eq!(
            world.state.read(1, block),
            Some(Read::Zero),
            "block {block}"
        );
    }
    assert_eq!(world.state.read(1, 16), Some(Read::Image), "data");
}

/// Once the set is dropped no cut reads by it, also a cut made whole
/// again later: after a mismatch lets every held cut go, the next cut
/// counts the whole volume as changed with a `lo` that is not 0, and a
/// block of a hole that was written and uploaded before the drop reads
/// from the image, though the dropped set still names its chunk. Each
/// of the two conditions that keep it so (the set holds, the cut's `lo`
/// is 0) covers the other: planted together they are caught here.
#[test]
fn a_cut_made_whole_after_the_drop_reads_the_holes_written_before_it() {
    let steps = [
        Step::Write(1, 1),
        Step::Cut,
        Step::Flushed,
        Step::Release,
        Step::Write(16, 1),
        Step::Cut,
        Step::Flushed,
    ];
    let mut world = run_in(true, &steps, 0, 64, None).expect("runs");
    assert_eq!(world.state.figures().holes, Holes::Dropped);
    assert_ne!(world.disk.image[1], 0, "block 1 was written");
    assert_eq!(world.state.abandon_all(), [2]);
    let number = world.state.freeze(&marked(3), true);
    world.state.flushed(number);
    assert!(world.state.is_whole_cut(number));
    assert_eq!(world.state.held().first().map(|c| c.lo), Some(1));
    assert_eq!(world.state.read(number, 1), Some(Read::Image));
    assert_eq!(world.state.read(number, 2), Some(Read::Image));
    let slice = world.state.slice_from(number, 0, 64).expect("held");
    assert!(slice.zeroes.is_empty(), "{slice:?}");
    assert_eq!(slice.blocks, (0..64).collect::<Vec<u64>>());
}

/// A mismatch while the hole set holds (the review of #125, G1): every
/// held cut is let go, and their maps go to the open map with the
/// lowest `lo`, 0, so the set stays held and the next cut, whole and
/// with `lo` 0, reads by it. Its map still holds every block written
/// since the state began: block 1, written into a hole before the
/// mismatch, reads as written, and the rest of its chunk as zeros; so
/// do blocks 33 and 49, written into holes under the cuts let go. A
/// write into a hole after the mismatch makes no copy for the new cut.
/// The defects this catches: the open map cleared before the open epoch
/// is marked whole (the new cut would read block 1 as a hole's zeros),
/// and the set dropped at the mismatch (the write after it would be
/// copied).
#[test]
fn a_mismatch_while_the_holes_are_held_keeps_them_and_the_writes_before_it() {
    // Chunks 0, 2 and 3 (blocks 0 to 15 and 32 to 63) are holes, and
    // chunk 1 (16 to 31) is data.
    let steps = [
        Step::Write(1, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(33, 1),
        Step::Cut,
        Step::Write(49, 1),
        Step::Mismatch,
        Step::Write(50, 1),
        Step::Cut,
        Step::Flushed,
    ];
    let mut world = run_in(true, &steps, 0, 64, None).expect("runs");
    assert_eq!(world.state.figures().abandoned, 2);
    assert_eq!(world.state.figures().holes, Holes::Held);
    let held = world.state.held();
    assert_eq!(held.len(), 1, "{held:?}");
    let (number, lo) = (held[0].number, held[0].lo);
    assert_eq!((number, lo), (3, 0));
    assert!(world.state.is_whole_cut(number));
    for block in [1, 16, 31, 33, 49, 50] {
        assert_eq!(
            world.state.read(number, block),
            Some(Read::Image),
            "block {block}, written or data"
        );
    }
    for block in [0, 2, 15, 32, 34, 47, 48, 51, 63] {
        assert_eq!(
            world.state.read(number, block),
            Some(Read::Zero),
            "block {block}, a hole's"
        );
    }
    assert_eq!(world.state.figures().copied, 0);
    world.step(Step::Write(40, 1)).expect("written");
    assert_eq!(
        world.state.figures().copied,
        0,
        "a write into a hole after it"
    );
    assert_eq!(world.state.read(number, 40), Some(Read::Zero));
    world.step(Step::Release).expect("released");
    assert_eq!(world.state.figures().holes, Holes::Dropped);
}

/// Over random programs with mismatches, with and without the image's
/// holes, the bound at 2 blocks and at 64, every held cut reads as the
/// volume at its instant and the hole set holds exactly while a cut may
/// read by it (the review of #125, G1).
#[test]
fn every_held_cut_reads_as_the_volume_at_its_instant_through_mismatches() {
    let mut mismatches = 0;
    for holes in [false, true] {
        for bound in [2, 64] {
            for seed in 0..200 {
                let steps = program_with_mismatches(seed, 80);
                mismatches += steps.iter().filter(|s| **s == Step::Mismatch).count();
                if let Err(e) = run_in(holes, &steps, 0, bound, None) {
                    panic!("holes {holes}, bound {bound}, seed {seed}: {e}");
                }
            }
        }
    }
    assert!(mismatches > 1000, "{mismatches} mismatches");
}

/// The same with the daemon lost at every store of the region, a
/// mismatch's stores included: four programs for each bound.
#[test]
fn a_death_at_any_store_through_mismatches_leaves_every_held_cut_whole() {
    let mut runs = 0;
    for holes in [false, true] {
        for bound in [2, 64] {
            for seed in 0..4 {
                let steps = program_with_mismatches(seed, 50);
                assert!(steps.contains(&Step::Mismatch), "seed {seed}");
                let stores = stores_in(holes, &steps, 0, bound);
                for death in 0..stores {
                    runs += 1;
                    if let Err(e) = run_in(holes, &steps, 0, bound, Some(death)) {
                        panic!(
                            "holes {holes}, bound {bound}, seed {seed}, death at store {death}: {e}"
                        );
                    }
                }
            }
        }
    }
    assert!(runs > 500, "{runs} runs");
}

/// A copier for changes made while no cut is held: none needs a copy.
struct NoCopies;

impl Copier for NoCopies {
    fn read_image(&mut self, _: u64, _: &mut [u8]) -> io::Result<()> {
        Err(io::Error::other("no copy is needed while no cut is held"))
    }

    fn write_copies(&mut self, _: u32, _: &[u8]) -> io::Result<()> {
        Err(io::Error::other("no copy is needed while no cut is held"))
    }
}

/// The slices of the first cut over a large hole that blocks were
/// written into read the hole set once over, and not once for each gap
/// between those blocks (Codex on #125): a run of zeros ends at the next
/// block of the cut's map, and the look into the hole set for the run's
/// end stops there too. Before, each run's end was looked for to the
/// end of the hole, twice, which over a sparse 1 TiB volume made the
/// first upload's slicing cost the gaps times the volume, on the
/// store's queue thread.
#[test]
fn the_slices_of_a_large_hole_read_the_hole_set_once_over() {
    // 4 GiB: a hole set of 1024 words, an open map of 16384.
    const LARGE: u64 = 1 << 20;
    const APART: u64 = 512;
    let bound = 64 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(LARGE, records_for(bound)));
    let mut state = CutState::begin_with(
        region.clone(),
        LARGE * BLOCK_SIZE,
        bound,
        OWNER,
        Mutants(0),
        None,
        Some(&[(0, LARGE)]),
    );
    for block in (APART / 2..LARGE).step_by(APART as usize) {
        state.change(block, 1, &mut NoCopies).expect("the change");
    }
    let number = state.freeze(&marked(1), true);
    state.flushed(number);
    let before = region.loads();
    let (mut from, mut zeroes, mut blocks, mut slices) = (Some(0), 0, 0, 0);
    while let Some(at) = from {
        let slice = state.slice_from(number, at, usize::MAX).expect("held");
        zeroes += slice.zeroes.iter().map(|&(_, count)| count).sum::<u64>();
        blocks += slice.blocks.len() as u64;
        slices += 1;
        from = slice.next;
    }
    let loads = region.loads() - before;
    assert_eq!(blocks, LARGE / APART);
    assert_eq!(zeroes + blocks, LARGE);
    assert!(slices > 1, "the runs fill more than one slice");
    // One pass over the open map's words and the hole set's, with room
    // for the few loads each block of the map takes.
    let once = LARGE / 64 + hole_words(LARGE) as u64;
    assert!(loads <= 4 * once, "{loads} loads for {once} words");
}

/// The slices of the first cut over a sparse volume, a chunk of data in
/// every MiB and nothing written before the cut, read the open map's
/// summary and the hole set once over, in slices of 64 blocks as the
/// uploader takes them (F4 of the review of #125, Codex's P2 at
/// `af7b524`). Before, each slice looked for the next block of the map
/// from its first run to the volume's end: over 64 GiB, 37.6 million
/// loads, and about two minutes at a TiB, on the store's queue thread.
/// Counts of loads rather than times, so that the bounds hold on any
/// machine: one in proportion to a pass, and one on how the cost grows
/// with the volume.
#[test]
fn the_slices_of_a_sparse_volume_read_the_map_and_hole_set_once_over() {
    // 64 GiB: a summary of 4096 words, a hole set of 16384.
    const LARGE: u64 = 1 << 24;
    let (loads, once) = sparse_slicing(LARGE);
    assert!(loads <= 8 * once, "{loads} loads for {once}");
    // A quarter of the volume costs about a quarter: the code at
    // `af7b524` made 3.1 million loads at 16 GiB, a twelfth.
    let (quarter, _) = sparse_slicing(LARGE / 4);
    assert!(
        loads <= 5 * quarter,
        "{loads} loads at 64 GiB, {quarter} at 16 GiB"
    );
}

/// Maps of `blocks` blocks in a region of their own.
fn maps_alone(blocks: u64) -> (Maps, MemRegion) {
    (Maps::new(0, blocks), MemRegion::new(Maps::words(blocks)))
}

/// [`Maps::set_words`] gives the words that are not zero in any of the
/// maps, in order and each once: one that a summary still names and that
/// holds no block any more is not among them (design §5.2; M29 and M30 of
/// FIP-0001's list of defects).
#[test]
fn the_words_set_in_several_maps_are_those_not_zero_in_order() {
    const BLOCKS: u64 = 10_000;
    let (maps, mut region) = maps_alone(BLOCKS);
    // Words 2, 5, 6 and 130, two of them next to each other.
    let first = [5 * 64, 6 * 64 + 63, 9 * 64 + 1, 130 * 64];
    for (map, block) in first.map(|block| (0, block)) {
        maps.insert(&mut region, map, block);
    }
    for (map, block) in [(1, 2 * 64 + 3), (1, 5 * 64 + 7), (1, 7 * 64)] {
        maps.insert(&mut region, map, block);
    }
    maps.remove_range(&mut region, 0, 9 * 64, 64);
    maps.remove_range(&mut region, 1, 7 * 64, 1);
    assert_eq!(maps.noted_words(&region, 0), [5, 6, 9, 130]);
    assert_eq!(maps.noted_words(&region, 1), [2, 5, 7]);
    assert_eq!(maps.set_words(&region, &[0, 1]), [2, 5, 6, 130]);
    assert_eq!(maps.set_words(&region, &[1, 0]), [2, 5, 6, 130]);
    assert_eq!(maps.set_words(&region, &[1]), [2, 5]);
    assert!(maps.set_words(&region, &[2]).is_empty());
}

/// [`Maps::weight`] is the number of words that a pass over the map
/// visits, so that a taking moves the cheaper part (design §5.2; M71 and
/// M72 of FIP-0001's list of defects).
#[test]
fn the_weight_of_a_map_is_the_words_a_pass_visits() {
    const BLOCKS: u64 = 10_000;
    let (maps, mut region) = maps_alone(BLOCKS);
    assert_eq!(maps.weight(&region, 0), 0);
    // Three words that one word of the summary names, and one of the next.
    for block in [0, 1, 64, 63 * 64, 64 * 64] {
        maps.insert(&mut region, 0, block);
    }
    maps.insert(&mut region, 1, 0);
    assert_eq!(maps.weight(&region, 0), 4);
    assert_eq!(maps.weight(&region, 1), 1);
    // A word that holds no block any more is visited while it is named.
    maps.remove_range(&mut region, 0, 64, 1);
    assert_eq!(maps.weight(&region, 0), 4);
    assert_eq!(maps.noted_words(&region, 0).len(), 4);
}

/// [`Maps::blocks_from`] gives one block at least, or a caller that asks
/// for none would never get on (design §5.3; M79 of FIP-0001's list of
/// defects).
#[test]
fn a_slice_of_no_blocks_holds_one() {
    let (maps, mut region) = maps_alone(200);
    for block in [3, 130] {
        maps.insert(&mut region, 0, block);
    }
    assert_eq!(maps.blocks_from(&region, &[0], 0, 0), (vec![3], Some(130)));
    assert_eq!(maps.blocks_from(&region, &[0], 4, 0), (vec![130], None));
    assert_eq!(maps.blocks_from(&region, &[0], 131, 0), (vec![], None));
}

/// A list of a dense map reads each of its words a few times, and not
/// once a block: its 257 blocks lie in five words, and a look a block
/// made 514 loads (the review of #429).
#[test]
fn a_list_of_a_dense_map_reads_its_words_and_not_its_blocks() {
    let (maps, mut region) = maps_alone(RUN_LOOK);
    maps.insert_range(&mut region, 0, 0, 257);
    let before = region.loads();
    let list = maps.blocks_from(&region, &[0], 0, 256);
    let loads = region.loads() - before;
    assert_eq!(list, ((0..256).collect(), Some(256)));
    assert!(loads <= 4 * 5, "{loads} loads for five words");
}

/// A bit past the volume's last block is no block, in either listing: a
/// word stored whole can have one (design §5.2; M80 and M89 of FIP-0001's
/// list of defects).
#[test]
fn a_bit_past_the_end_of_the_volume_is_not_listed() {
    let (maps, mut region) = maps_alone(130);
    // Blocks 128 and 129 are the volume's last; 130 and 191 are none.
    maps.put_word(&mut region, 0, 2, 0b111 | 1 << 63);
    maps.insert(&mut region, 1, 5);
    assert_eq!(maps.blocks(&region, &[0, 1]), [5, 128, 129]);
    for limit in [2, 3, 64] {
        let (listed, next) = maps.blocks_from(&region, &[0, 1], 6, limit);
        assert_eq!((listed, next), (vec![128, 129], None), "limit {limit}");
    }
    assert_eq!(maps.blocks_from(&region, &[0], 130, 1), (vec![], None));
}

/// [`Maps::first_in`] passes on every map that it is given: the first
/// block may lie in any of them.
#[test]
fn the_first_block_of_two_maps_is_found_in_either() {
    let (maps, mut region) = maps_alone(200);
    maps.insert(&mut region, 0, 130);
    maps.insert(&mut region, 1, 5);
    assert_eq!(maps.first_in(&region, &[0, 1], 0, 200), Some(5));
    assert_eq!(maps.first_in(&region, &[1, 0], 0, 200), Some(5));
    assert_eq!(maps.first_in(&region, &[0, 1], 6, 200), Some(130));
}

/// A run of zeros is not cut where a look for its end stops, every
/// [`RUN_LOOK`] blocks, and it ends at the next block of the cut's map
/// however many stretches away that lies: at the first block of one,
/// at its last, or with none to the volume's end (F4 of the review of
/// #125).
#[test]
fn a_run_of_zeros_goes_on_over_the_looks_to_the_next_block_of_the_map() {
    const BLOCKS: u64 = 4 * RUN_LOOK;
    let bound = 64 * BLOCK_SIZE;
    let written = [
        None,
        Some(RUN_LOOK - 1),
        Some(RUN_LOOK + 5),
        Some(2 * RUN_LOOK),
        Some(BLOCKS - 1),
    ];
    for written in written {
        let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
        let mut state = CutState::begin_with(
            region,
            BLOCKS * BLOCK_SIZE,
            bound,
            OWNER,
            Mutants(0),
            None,
            Some(&[(0, BLOCKS)]),
        );
        if let Some(block) = written {
            state.change(block, 1, &mut NoCopies).expect("the change");
        }
        let number = state.freeze(&marked(1), true);
        state.flushed(number);
        let slice = state.slice_from(number, 7, 64).expect("held");
        let (zeroes, blocks) = match written {
            None => (vec![(7, BLOCKS - 7)], vec![]),
            Some(block) if block + 1 == BLOCKS => (vec![(7, block - 7)], vec![block]),
            Some(block) => (
                vec![(7, block - 7), (block + 1, BLOCKS - block - 1)],
                vec![block],
            ),
        };
        assert_eq!(slice.zeroes, zeroes, "written {written:?}");
        assert_eq!(slice.blocks, blocks, "written {written:?}");
        assert_eq!(slice.next, None, "written {written:?}");
    }
}

/// The slices of the first cut over an empty volume, one hole from end
/// to end, read the cut's map and the hole set once over, though its
/// one run of zeros crosses every stretch of [`RUN_LOOK`] blocks: each
/// look goes on from where the last one stopped, in the map and in the
/// hole set. So with one block written, in the middle or last (G3 of
/// the review of #125: a look into the hole set, or into the map, from
/// the run's first block at every stretch made 33.6 million loads, or
/// 8.4 million, at 64 GiB, where the code makes about 29,000; no other
/// cost test has a run longer than a stretch).
#[test]
fn a_run_of_zeros_over_an_empty_volume_reads_the_map_and_hole_set_once_over() {
    // 64 GiB: 4096 stretches, a summary of 4096 words, a hole set of
    // 16384.
    const LARGE: u64 = 1 << 24;
    for written in [None, Some(LARGE / 2 + 3), Some(LARGE - 1)] {
        let (loads, once) = empty_slicing(LARGE, written);
        assert!(
            loads <= 4 * once,
            "written {written:?}: {loads} loads for {once}"
        );
    }
    // A quarter of the volume costs about a quarter: either look from
    // the run's first block makes it a sixteenth.
    let (loads, _) = empty_slicing(LARGE, None);
    let (quarter, _) = empty_slicing(LARGE / 4, None);
    assert!(
        loads <= 5 * quarter,
        "{loads} loads at 64 GiB, {quarter} at 16 GiB"
    );
}

/// The loads that the slices of the first cut over an empty volume of
/// `large` blocks take, in slices of 64 blocks, with block `written`
/// written before the cut; and one pass over the open map's summary
/// and the hole set.
fn empty_slicing(large: u64, written: Option<u64>) -> (u64, u64) {
    let bound = 64 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(large, records_for(bound)));
    let mut state = CutState::begin_with(
        region.clone(),
        large * BLOCK_SIZE,
        bound,
        OWNER,
        Mutants(0),
        None,
        Some(&[(0, large)]),
    );
    if let Some(block) = written {
        state.change(block, 1, &mut NoCopies).expect("the change");
    }
    let number = state.freeze(&marked(1), true);
    state.flushed(number);
    let before = region.loads();
    let (mut from, mut zeroes, mut blocks) = (Some(0), Vec::new(), Vec::new());
    while let Some(at) = from {
        let slice = state.slice_from(number, at, 64).expect("held");
        zeroes.extend(slice.zeroes);
        blocks.extend(slice.blocks);
        from = slice.next;
    }
    let loads = region.loads() - before;
    let runs: Vec<(u64, u64)> = match written {
        None => vec![(0, large)],
        Some(block) => [(0, block), (block + 1, large - block - 1)]
            .into_iter()
            .filter(|&(_, count)| count > 0)
            .collect(),
    };
    assert_eq!(zeroes, runs, "written {written:?}");
    assert_eq!(blocks, Vec::from_iter(written), "written {written:?}");
    (loads, large / 64 / 64 + hole_words(large) as u64)
}

/// The slices of a cut that discarded the whole volume and wrote nothing
/// read the summary of its map once over: a look for the next changed
/// block goes no further than one for the next discarded block. To the
/// volume's end from each slice, it alone made 2.1 million loads at 4 GiB
/// and 33.6 million at 16 GiB (the review of #429).
#[test]
fn the_slices_of_a_discarded_volume_read_the_map_once_over() {
    // 16 GiB, and a quarter.
    const LARGE: u64 = 1 << 22;
    let loads = discarded_slicing(LARGE);
    // Each block is looked for in the cut's map as it is named.
    assert!(loads <= 4 * LARGE, "{loads} loads for {LARGE} blocks");
    let quarter = discarded_slicing(LARGE / 4);
    assert!(
        loads <= 5 * quarter,
        "{loads} loads at 16 GiB, {quarter} at 4 GiB"
    );
}

/// The loads that the slices of 64 blocks take of a cut over a volume of
/// `large` blocks that was discarded whole. The cut is not whole: it has
/// its own changes, and has none.
fn discarded_slicing(large: u64) -> u64 {
    let (region, mut state) = with_no_block_present(large);
    assert_eq!(state.discard(0, large), large);
    let number = state.freeze(&marked(1), true);
    state.flushed(number);
    let before = region.loads();
    let (mut from, mut discards) = (Some(0), 0);
    while let Some(at) = from {
        let slice = state.slice_from(number, at, 64).expect("held");
        assert!(slice.blocks.is_empty() && slice.zeroes.is_empty());
        discards += slice.discards.iter().map(|&(_, n)| n).sum::<u64>();
        from = slice.next;
    }
    let loads = region.loads() - before;
    assert_eq!(discards, large);
    loads
}

/// A state begun over a volume of `blocks` blocks of which none is
/// present, so that its cuts have their own changes alone; and its
/// region.
fn with_no_block_present(blocks: u64) -> (MemRegion, CutState<MemRegion>) {
    let bound = 64 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(blocks, records_for(bound)));
    let state = CutState::begin_with(
        region.clone(),
        blocks * BLOCK_SIZE,
        bound,
        OWNER,
        Mutants(0),
        Some(&[]),
        None,
    );
    (region, state)
}

/// The list of what a cut wrote and what it discarded goes on over the
/// stretches of [`RUN_LOOK`] blocks that it is looked for in, whichever
/// of the two the next block is: both in one word, at the edges of a
/// stretch, and after stretches that have one of them or none.
#[test]
fn a_list_of_writes_and_discards_goes_on_over_the_looks() {
    const BLOCKS: u64 = 7 * RUN_LOOK + 100;
    let written = [3, 9, 70, RUN_LOOK - 1, 4 * RUN_LOOK + 65, BLOCKS - 40];
    let discarded = [
        (5, 3),
        (130, 2),
        (RUN_LOOK, 1),
        (3 * RUN_LOOK - 1, 2),
        (4 * RUN_LOOK + 66, 1),
        (BLOCKS - 1, 1),
    ];
    let (_, mut state) = with_no_block_present(BLOCKS);
    for block in written {
        state.change(block, 1, &mut NoCopies).expect("the change");
    }
    let mut all = written.to_vec();
    for (first, count) in discarded {
        state.discard(first, count);
        all.extend(first..first + count);
    }
    all.sort_unstable();
    let number = state.freeze(&marked(1), true);
    state.flushed(number);
    for limit in [1, 2, 5, 64] {
        for from in (0..=all.len()).map(|n| if n == 0 { 0 } else { all[n - 1] + 1 }) {
            let rest: Vec<u64> = all.iter().copied().filter(|&b| b >= from).collect();
            let listed = rest[..limit.min(rest.len())].to_vec();
            let got = state.map_from(number, from, limit).expect("held");
            assert_eq!(
                got,
                (listed, rest.get(limit).copied()),
                "from {from}, limit {limit}"
            );
        }
    }
}

/// A list of written blocks asks of the plane of the discards what lies
/// up to the end of each word that it lists, and no more (the review of
/// #429): 64 words here. The plane's summary still names each of them,
/// since a write takes the bit of the word alone, so a look to the end of
/// the stretch for each word of the list reads 64 of them, then 63, and so
/// on: 2080, and the summary's word 64 times.
#[test]
fn a_list_of_written_blocks_reads_each_word_of_the_plane_once() {
    const BLOCKS: u64 = 64 * 64;
    let (_, mut state) = with_no_block_present(BLOCKS);
    let written: Vec<u64> = (0..64).map(|word| 64 * word + 7).collect();
    for &block in &written {
        assert_eq!(state.discard(block, 1), 1);
    }
    for &block in &written {
        state.change(block, 1, &mut NoCopies).expect("the change");
    }
    let number = state.freeze(&marked(1), true);
    state.flushed(number);
    let before = skyzfs_proved::state::planted::plane_loads();
    let listed = state.map_from(number, 0, 64).expect("held");
    let loads = skyzfs_proved::state::planted::plane_loads() - before;
    assert_eq!(listed, (written, None));
    // Each time the summary's word, and the one word that it names there.
    assert_eq!(loads, 2 * 64, "words of the plane read");
}

/// A discard notes the blocks of its range that the volume has, and says
/// how many those are, noted before or not (P64). None is noted past the
/// end, nor for a range that begins there, however long.
#[test]
fn a_discard_notes_its_range_up_to_the_end_of_the_volume() {
    let mut state = begun_in(&refusing_region());
    for (first, count, noted) in [
        (BLOCKS - 3, 10, 3),
        (BLOCKS - 3, u64::MAX, 3),
        (BLOCKS - 1, 1, 1),
        (BLOCKS, 1, 0),
        (BLOCKS + 5, u64::MAX, 0),
        (u64::MAX, u64::MAX, 0),
        (7, 0, 0),
        (6, 2, 2),
        (7, 2, 2),
    ] {
        assert_eq!(state.discard(first, count), noted, "{first} + {count}");
    }
    let cut = state.freeze(&marked(1), true);
    let expected = [6, 7, 8, BLOCKS - 3, BLOCKS - 2, BLOCKS - 1];
    assert_eq!(state.discarded(cut), expected);
}

/// A `cache` volume's state notes no discard (P51), so its cut holds the
/// block's content, or leaves it as before; also once its open map was
/// filled for a promotion, which does not make it a `complete` volume's
/// (P70).
#[test]
fn a_cache_volumes_state_notes_no_discard() {
    let present = [(3, 2)];
    let region = refusing_region();
    let owner = OWNER;
    let mut state =
        CutState::begin_present(region, SIZE, REFUSING_BOUND, owner, Mutants(0), &present);
    assert_eq!(state.discard(3, 1), 0);
    assert!(!state.holds_discards());
    state.hold_every_block_if_whole();
    assert_eq!(state.discard(3, 1), 0, "filled for a promotion");
    assert!(!state.holds_discards());
    let cut = state.freeze(&marked(1), true);
    assert_eq!(state.discarded(cut), Vec::<u64>::new());
    assert_eq!(state.read(cut, 3), Some(Read::Image));
}

/// Every discard goes at once with cuts held (P64): the open map's, those
/// of the cut being uploaded, of the one that waits and of the one whose
/// flush is under way. What changed stays.
#[test]
fn clearing_the_discards_takes_those_of_the_held_cuts_too() {
    let region = refusing_region();
    let (mut state, mut io) = first_uploaded(&region);
    let mut maps = Vec::new();
    for number in 2..=4 {
        write_block(&mut state, &mut io, 10 * number, number);
        assert_eq!(state.discard(100 + number, 1), 1);
        assert_eq!(state.freeze(&marked(number), true), number);
        if number < 4 {
            state.flushed(number);
        }
        assert_eq!(state.discarded(number), [100 + number]);
        maps.push((number, vec![10 * number]));
    }
    assert_eq!(state.discard(110, 1), 1);
    state.clear_discards();
    assert!(!state.holds_discards());
    for (number, changed) in maps {
        assert_eq!(state.discarded(number), Vec::<u64>::new(), "cut {number}");
        assert_eq!(state.map(number), changed, "cut {number}");
    }
}

/// Slices of the first cut over volumes of a few stretches of
/// [`RUN_LOOK`] blocks and part of one, with holes and writes at
/// random, many of them at or beside the edge of a stretch, of a hole
/// or of a chunk, taken from the volume's start with limits at random:
/// together they read every block once and in order, as zeros where it
/// lay in a hole and was not written before the cut, as a block
/// otherwise; a run of zeros goes on as long as the zeros do; and no
/// slice has more blocks than its limit or more runs than
/// [`SLICE_ZERO_RUNS`] (G4 of the review of #125: no other test slices
/// at random across the edge of a stretch).
#[test]
fn random_slices_over_several_stretches_read_each_block_once_as_the_holes_say() {
    let bound = 64 * BLOCK_SIZE;
    let (mut crossing, mut at_edges) = (0, 0);
    for seed in 0..64u64 {
        let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = move |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n.max(1)
        };
        let stretches = 1 + next(4);
        let blocks = stretches * RUN_LOOK + next(RUN_LOOK);
        let chunks = blocks.div_ceil(HOLE_BLOCKS);
        // The edges of the stretches, the volume's end among them.
        let edges: Vec<u64> = (1..=stretches)
            .map(|k| k * RUN_LOOK)
            .chain([blocks])
            .collect();
        let mut holes = Vec::new();
        for _ in 0..=next(12) {
            let first = match next(3) {
                0 => next(chunks),
                // At a stretch's edge, or a chunk or two before it.
                _ => {
                    (edges[next(edges.len() as u64) as usize] / HOLE_BLOCKS).saturating_sub(next(3))
                }
            };
            let count = 1 + match next(3) {
                0 => next(4),
                1 => next(RUN_LOOK / HOLE_BLOCKS),
                _ => next(chunks),
            };
            holes.push((first * HOLE_BLOCKS, count * HOLE_BLOCKS));
        }
        if next(8) == 0 {
            holes.push((0, blocks));
        }
        let mut writes = Vec::new();
        for _ in 0..next(48) {
            let edge = edges[next(edges.len() as u64) as usize];
            let (first, count) = holes[next(holes.len() as u64) as usize];
            let at = match next(4) {
                0 => next(blocks),
                // At a stretch's edge, or a block or two either side.
                1 => (edge + next(5)).saturating_sub(2),
                // At a hole's first or last block, or just outside.
                2 if next(2) == 0 => (first + next(3)).saturating_sub(1),
                2 => (first + count + next(3)).saturating_sub(2),
                // Inside the chunk before or after a stretch's edge.
                _ => (edge + HOLE_BLOCKS / 2).saturating_sub(next(2) * HOLE_BLOCKS),
            };
            let count = if next(4) == 0 { 1 + next(40) } else { 1 };
            if at < blocks {
                writes.push((at, count.min(blocks - at)));
            }
        }
        // What the cut reads as zeros, from the holes as given: a chunk
        // a hole holds whole, up to the volume's end.
        let in_hole = |block: u64| {
            let start = block / HOLE_BLOCKS * HOLE_BLOCKS;
            let end = (start + HOLE_BLOCKS).min(blocks);
            holes
                .iter()
                .any(|&(first, count)| first <= start && end <= (first + count).min(blocks))
        };
        let mut zero: Vec<bool> = (0..blocks).map(in_hole).collect();
        for &(at, count) in &writes {
            for block in at..at + count {
                zero[block as usize] = false;
            }
        }
        let zero = |block: u64| zero.get(block as usize).copied().unwrap_or(false);
        let region = MemRegion::new(words_for(blocks, records_for(bound)));
        let mut state = CutState::begin_with(
            region,
            blocks * BLOCK_SIZE,
            bound,
            OWNER,
            Mutants(0),
            None,
            Some(&holes),
        );
        for &(at, count) in &writes {
            state.change(at, count, &mut NoCopies).expect("the change");
        }
        let number = state.freeze(&marked(1), true);
        state.flushed(number);
        let case = format!("seed {seed}, {blocks} blocks");
        let (mut from, mut at) = (Some(0), 0);
        while let Some(start) = from {
            assert_eq!(start, at, "{case}");
            let limit = match next(3) {
                0 => 1,
                1 => 1 + next(64) as usize,
                _ => usize::MAX,
            };
            let slice = state.slice_from(number, start, limit).expect("held");
            assert!(slice.blocks.len() <= limit, "{case}: from {start}");
            assert!(
                slice.zeroes.len() <= SLICE_ZERO_RUNS,
                "{case}: from {start}"
            );
            let mut read: Vec<(u64, u64, bool)> = slice
                .zeroes
                .iter()
                .map(|&(first, count)| (first, count, true))
                .chain(slice.blocks.iter().map(|&block| (block, 1, false)))
                .collect();
            read.sort_unstable();
            assert!(!read.is_empty(), "{case}: from {start}");
            for (first, count, zeros) in read {
                assert_eq!(first, at, "{case}: a gap or an overlap");
                assert!(count > 0, "{case}: an empty run at {first}");
                let end = first + count;
                if zeros {
                    assert!(
                        (first..end).all(zero),
                        "{case}: the run ({first}, {count}) reads a block"
                    );
                    assert!(!zero(end), "{case}: the run ({first}, {count}) stops short");
                    crossing += u64::from(first / RUN_LOOK < (end - 1) / RUN_LOOK);
                    at_edges += u64::from(end % RUN_LOOK == 0 && end < blocks);
                } else {
                    assert!(!zero(first), "{case}: block {first} read, not zeros");
                }
                at = end;
            }
            assert_eq!(slice.next, (at < blocks).then_some(at), "{case}");
            from = slice.next;
        }
        assert_eq!(at, blocks, "{case}");
    }
    // The cases reach what they are for: runs across a stretch's edge,
    // and runs that end at one.
    assert!(crossing >= 20, "{crossing} runs cross an edge");
    assert!(at_edges >= 5, "{at_edges} runs end at an edge");
}

/// The loads that the slices of the first cut over a volume of `large`
/// blocks take, a chunk of data in every MiB, in slices of 64 blocks;
/// and what they would be at a few loads for each block read and each
/// run, and one pass over the open map's summary and the hole set.
fn sparse_slicing(large: u64) -> (u64, u64) {
    const MIB: u64 = (1 << 20) / BLOCK_SIZE;
    const SLICE: usize = 64;
    let bound = 64 * BLOCK_SIZE;
    let holes: Vec<(u64, u64)> = (0..large / MIB)
        .map(|mib| (mib * MIB + HOLE_BLOCKS, MIB - HOLE_BLOCKS))
        .collect();
    let region = MemRegion::new(words_for(large, records_for(bound)));
    let mut state = CutState::begin_with(
        region.clone(),
        large * BLOCK_SIZE,
        bound,
        OWNER,
        Mutants(0),
        None,
        Some(&holes),
    );
    let number = state.freeze(&marked(1), true);
    state.flushed(number);
    let before = region.loads();
    let (mut from, mut zeroes, mut runs, mut blocks) = (Some(0), 0, 0, 0);
    while let Some(at) = from {
        let slice = state.slice_from(number, at, SLICE).expect("held");
        assert!(slice.blocks.len() <= SLICE);
        zeroes += slice.zeroes.iter().map(|&(_, count)| count).sum::<u64>();
        runs += slice.zeroes.len() as u64;
        blocks += slice.blocks.len() as u64;
        from = slice.next;
    }
    let loads = region.loads() - before;
    assert_eq!(blocks, large / MIB * HOLE_BLOCKS);
    assert_eq!(runs, large / MIB);
    assert_eq!(zeroes + blocks, large);
    let once = blocks + runs + large / 64 / 64 + hole_words(large) as u64;
    (loads, once)
}

/// The bit that says a block of a hole was written is the block's bit
/// in the open map, stored before the write is begun, so a death
/// between the bit and the write, or between the write and its answer,
/// leaves a state in which the next cut reads the block from the image:
/// as written where the write landed, or as zeros where it did not,
/// and either is right for a write not acknowledged. Without the bit
/// the cut would read zeros over the data the write left.
#[test]
fn a_death_between_a_holes_bit_and_its_write_reads_the_image() {
    for landed in [false, true] {
        let mut world = run_in(true, &[], 0, 64, None).expect("runs");
        world
            .state
            .change(5, 1, &mut world.disk)
            .expect("the change");
        // The daemon dies before or after the write lands, and before
        // the write is answered.
        if landed {
            world.disk.image[5] = 77;
        }
        let mut state = CutState::restore(
            world.region.clone(),
            SIZE,
            64 * BLOCK_SIZE,
            OWNER,
            Mutants(0),
        )
        .map_err(|(e, _)| e)
        .expect("taken up");
        let number = state.freeze(&marked(1), true);
        state.flushed(number);
        assert_eq!(state.read(number, 5), Some(Read::Image), "landed {landed}");
        assert_eq!(state.read(number, 4), Some(Read::Zero), "landed {landed}");
        let slice = state.slice_from(number, 0, 64).expect("held");
        assert_eq!(slice.zeroes.first(), Some(&(0, 5)), "landed {landed}");
        assert_eq!(slice.blocks.first(), Some(&5), "landed {landed}");
    }
}

/// A cut that holds the whole volume from the state's beginning reads
/// its holes as runs of zeros and the rest as blocks, in slices: the
/// runs end at a chunk of data or at a block of the cut's map, and a
/// block written after the instant is in a run.
#[test]
fn a_whole_cut_slices_its_holes_as_runs_of_zeros() {
    let steps = [
        Step::Write(1, 1),
        Step::Write(64, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(33, 1),
    ];
    let world = run_in(true, &steps, 0, 64, None).expect("runs");
    let slice = world.state.slice_from(1, 0, 1000).expect("held");
    let blocks: Vec<u64> = std::iter::once(1)
        .chain(16..32)
        .chain(64..80)
        .chain(96..112)
        .chain(160..192)
        .collect();
    assert_eq!(slice.blocks, blocks);
    assert_eq!(
        slice.zeroes,
        vec![(0, 1), (2, 14), (32, 32), (80, 16), (112, 48), (192, 8)]
    );
    assert_eq!(slice.next, None);
    // From inside a run, and with a limit that ends inside the data.
    let slice = world.state.slice_from(1, 40, 3).expect("held");
    assert_eq!(slice.zeroes, vec![(40, 24)]);
    assert_eq!(slice.blocks, vec![64, 65, 66]);
    assert_eq!(slice.next, Some(67));
    // The cut after it, made against it, has no runs.
    let mut world = world;
    world.step(Step::Release).expect("released");
    world.step(Step::Cut).expect("cut");
    let slice = world.state.slice_from(2, 0, 1000).expect("held");
    assert_eq!((slice.blocks, slice.zeroes), (vec![33], vec![]));
}

/// A slice names at most [`SLICE_ZERO_RUNS`] runs: a volume of
/// alternating chunks of holes and data, 300 of each, is read in two
/// slices of runs.
#[test]
fn a_slice_names_at_most_its_runs_of_zeros() {
    const CHUNKS: u64 = 600;
    let blocks = CHUNKS * HOLE_BLOCKS;
    let size = blocks * BLOCK_SIZE;
    let bound = 64 * BLOCK_SIZE;
    let holes: Vec<(u64, u64)> = (0..CHUNKS)
        .step_by(2)
        .map(|chunk| (chunk * HOLE_BLOCKS, HOLE_BLOCKS))
        .collect();
    let region = MemRegion::new(words_for(blocks, records_for(bound)));
    let mut state =
        CutState::begin_with(region, size, bound, OWNER, Mutants(0), None, Some(&holes));
    assert_eq!(state.figures().hole_chunks, CHUNKS / 2);
    let number = state.freeze(&marked(1), true);
    let first = state.slice_from(number, 0, usize::MAX).expect("held");
    assert_eq!(first.zeroes.len(), SLICE_ZERO_RUNS);
    assert_eq!(
        first.blocks.len() as u64,
        (SLICE_ZERO_RUNS as u64 - 1) * HOLE_BLOCKS
    );
    let next = first.next.expect("more");
    assert_eq!(next, (2 * SLICE_ZERO_RUNS as u64 - 1) * HOLE_BLOCKS);
    let second = state.slice_from(number, next, usize::MAX).expect("held");
    assert_eq!(
        second.zeroes.len() as u64,
        CHUNKS / 2 - SLICE_ZERO_RUNS as u64
    );
    assert_eq!(second.next, None);
}

/// Cut 1 of a new state, over blocks 2 to 149 discarded and blocks 0 and
/// 60 written, is read in slices of `limit`: in a world with holes the
/// cut reads them as zeros, in one without it does not. No slice names
/// more than `limit` blocks to read and to discard together (one where that
/// is 0), each goes on, and the slices hold every block once. With `more`
/// planted.
fn slices_over_a_long_discard(holes: bool, limit: usize, more: u32) -> Result<(), String> {
    let steps = [
        Step::Discard(2, 148),
        Step::Write(0, 1),
        Step::Write(60, 1),
        Step::Cut,
        Step::Flushed,
    ];
    let world = run_with(holes, &steps, 0, more, 64, None)?;
    let (mut from, mut covered) = (Some(0), Vec::new());
    while let Some(at) = from {
        let slice = world.state.slice_from(1, at, limit).expect("held");
        let discards: u64 = slice.discards.iter().map(|&(_, n)| n).sum();
        let named = slice.blocks.len() as u64 + discards;
        if named > limit.max(1) as u64 {
            return Err(format!(
                "holes {holes}, limit {limit}: the slice from {at} names {named} blocks"
            ));
        }
        assert!(
            slice.next.is_none_or(|next| next > at),
            "holes {holes}, limit {limit}: the slice from {at} goes nowhere"
        );
        for runs in slice.discards.windows(2) {
            let end = runs[0].0 + runs[0].1;
            assert!(end < runs[1].0, "two runs of discards that are one");
        }
        covered.extend(slice.blocks);
        for (first, n) in slice.zeroes.into_iter().chain(slice.discards) {
            covered.extend(first..first + n);
        }
        from = slice.next;
    }
    covered.sort_unstable();
    assert_eq!(covered, (0..BLOCKS).collect::<Vec<u64>>());
    Ok(())
}

/// A discarded block counts in a slice's limit as a block to read does,
/// whether or not the cut reads holes as zeros: a slice is one turn of
/// the queue's thread, and must not grow with the range discarded. One that
/// is asked for no block names one, or the upload would never get on (CS305
/// of FIP-0001's list of defects).
#[test]
fn a_slice_counts_the_discarded_blocks_in_its_limit() {
    for holes in [false, true] {
        for limit in [0, 1, 7, 64] {
            if let Err(e) = slices_over_a_long_discard(holes, limit, 0) {
                panic!("{e}");
            }
        }
    }
    // A cut that has its own changes alone, and is asked for no block.
    let steps = [
        Step::Cut,
        Step::Flushed,
        Step::Release,
        Step::Write(0, 1),
        Step::Discard(2, 3),
        Step::Cut,
        Step::Flushed,
    ];
    let state = run(&steps, 0, 64, None).expect("runs").state;
    let slice = state.slice_from(2, 0, 0).expect("held");
    assert_eq!((slice.blocks, slice.next), (vec![0], Some(2)));
    let slice = state.slice_from(2, 2, 0).expect("held");
    assert_eq!((slice.discards, slice.next), (vec![(2, 1)], Some(3)));
    let uncounted = MoreMutants::SLICE_DISCARDS_UNCOUNTED;
    assert!(
        slices_over_a_long_discard(true, 64, uncounted).is_err(),
        "a slice that does not count them: not noticed"
    );
}

/// The hole set holds while a cut with `lo` 0 is held, is still held
/// when such a cut is abandoned at the bound and its map goes to the
/// cut that waits, and is dropped once the first cut is uploaded; the
/// cut after it reads by its own map. A death at any store of these
/// steps leaves the same (the world checks the set after every step).
#[test]
fn the_hole_set_holds_until_the_first_whole_cut_is_uploaded() {
    // A bound of one block: block 16's copy is cut 1's, and block 17's
    // abandons cut 1, whose map and `lo` 0 go to cut 2.
    let abandoning = [
        Step::Cut,
        Step::Flushed,
        Step::Write(16, 1),
        Step::Cut,
        Step::Flushed,
        Step::Write(17, 1),
    ];
    let world = run_in(true, &abandoning, 0, 1, None).expect("runs");
    assert_eq!(world.abandoned, 1, "the bound let no cut go");
    assert_eq!(
        world
            .state
            .held()
            .first()
            .map(|c| (c.number, c.lo, c.phase)),
        Some((2, 0, Phase::Uploading))
    );
    assert_eq!(world.state.figures().holes, Holes::Held);
    assert_eq!(world.state.read(2, 0), Some(Read::Zero));
    let mut steps = abandoning.to_vec();
    steps.extend([Step::Release, Step::Write(0, 1), Step::Cut, Step::Flushed]);
    let world = run_in(true, &steps, 0, 1, None).expect("runs");
    assert_eq!(world.state.figures().holes, Holes::Dropped);
    assert_eq!(world.state.figures().hole_chunks, HOLE_CHUNKS.len() as u64);
    assert_eq!(
        world.state.held().first().map(|c| (c.number, c.lo)),
        Some((3, 2))
    );
    assert_eq!(world.state.read(3, 1), Some(Read::Unchanged));
    let stores = stores_in(true, &steps, 0, 1);
    for death in 0..stores {
        if let Err(e) = run_in(true, &steps, 0, 1, Some(death)) {
            panic!("death at store {death}: {e}");
        }
    }
}

/// A death at any store of a begin with holes leaves no state, or one
/// whose hole set is whole: the set is stored before the magic.
#[test]
fn a_daemon_lost_inside_a_begin_with_holes_leaves_the_set_whole_or_no_state() {
    quiet_deaths();
    let bound = 2 * BLOCK_SIZE;
    let mut deaths = 0;
    for death in 0u64.. {
        let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
        region.die_at(death);
        let done = catch_unwind(AssertUnwindSafe(|| {
            drop(CutState::begin_with(
                region.clone(),
                SIZE,
                bound,
                OWNER,
                Mutants(0),
                None,
                Some(&hole_ranges()),
            ));
        }));
        region.revive();
        match done {
            Ok(()) => break,
            Err(payload) => {
                if payload.downcast_ref::<Lost>().is_none() {
                    std::panic::resume_unwind(payload);
                }
            }
        }
        deaths += 1;
        if let Ok(mut state) = CutState::restore(region.clone(), SIZE, bound, OWNER, Mutants(0)) {
            let figures = state.figures();
            assert_eq!(
                (figures.holes, figures.hole_chunks),
                (Holes::Held, HOLE_CHUNKS.len() as u64),
                "a death at store {death}"
            );
            let number = state.freeze(&marked(1), true);
            let zeros = (0..BLOCKS)
                .filter(|&b| state.read(number, b) == Some(Read::Zero))
                .count() as u64;
            assert_eq!(zeros, 7 * HOLE_BLOCKS + 8, "a death at store {death}");
        }
    }
    assert!(deaths > 0);
}

/// Only whole chunks are holes: a range that covers a chunk in part
/// names none of it, ranges past the volume are cut at its end, and the
/// last chunk, shorter than the others, is a hole where all of it is.
#[test]
fn a_chunk_is_a_hole_only_where_all_of_it_is() {
    let bits = hole_bits(BLOCKS, &[(1, 40), (64, 15), (192, 100), (500, 3)]);
    let chunks: Vec<u64> = (0..hole_chunks(BLOCKS))
        .filter(|&c| (bits[(c / 64) as usize] >> (c % 64)) & 1 == 1)
        .collect();
    assert_eq!(chunks, vec![1, 12]);
    assert_eq!(hole_words(BLOCKS), 1);
}

/// A state's region in a file of `state/`, with what the state in it
/// says: the head of each file has the format.
struct Recorded {
    region: MemRegion,
    /// Each held cut's number, `lo`, phase and whether it opens as itself.
    cuts: Vec<(u64, u64, String, bool)>,
    reads: BTreeMap<(u64, u64), Read>,
    /// The cuts held, the bytes copied, the bound and the cuts abandoned.
    figures: (u64, u64, u64, u64),
    count: u64,
}

impl Recorded {
    fn of(text: &str) -> Self {
        let mut region = None;
        let mut cuts = Vec::new();
        let mut reads = BTreeMap::new();
        let (mut figures, mut count) = (None, None);
        for line in text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
        {
            let f: Vec<&str> = line.split(' ').collect();
            let n = |i: usize| f[i].parse::<u64>().expect("a number");
            match f[0] {
                "len" => region = Some(MemRegion::new(n(1) as usize)),
                "w" => {
                    let value = u64::from_str_radix(f[2], 16).expect("hex");
                    region
                        .as_mut()
                        .expect("len first")
                        .store(n(1) as usize, value);
                }
                "cut" => cuts.push((n(1), n(2), f[3].to_owned(), f[4] == "true")),
                "r" => {
                    let read = match f[3] {
                        "i" => Read::Image,
                        "z" => Read::Zero,
                        copy => Read::Copy(copy[1..].parse().expect("a slot")),
                    };
                    reads.insert((n(1), n(2)), read);
                }
                "figures" => figures = Some((n(1), n(2), n(3), n(4))),
                "count" => count = Some(n(1)),
                other => panic!("a line {other}"),
            }
        }
        Self {
            region: region.expect("a region"),
            cuts,
            reads,
            figures: figures.expect("the figures"),
            count: count.expect("the count"),
        }
    }

    /// The state, read as it is, with nothing finished: the held cuts,
    /// what each reads for every block, the figures and the count are as
    /// recorded.
    fn read_as_written(&self) -> CutState<MemRegion> {
        let bound = self.figures.2;
        let state = CutState::view(self.region.clone(), SIZE, bound, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state is read");
        let held: Vec<(u64, u64, String, bool)> = state
            .held()
            .iter()
            .map(|c| (c.number, c.lo, format!("{:?}", c.phase), c.itself))
            .collect();
        assert_eq!(held, self.cuts);
        for (number, ..) in &self.cuts {
            for block in 0..BLOCKS {
                let want = self
                    .reads
                    .get(&(*number, block))
                    .copied()
                    .unwrap_or(Read::Unchanged);
                assert_eq!(
                    state.read(*number, block),
                    Some(want),
                    "cut {number}, block {block}"
                );
            }
        }
        let f = state.figures();
        assert_eq!((f.held, f.copied, f.bound, f.abandoned), self.figures);
        assert_eq!(state.count(), self.count);
        state
    }
}

/// A region of version 2, as the code of version 2 wrote it
/// (`state/region-v2.txt`), is read as it was written: the same held
/// cuts, the same reads of every block and the same figures, with no
/// hole set; and it goes on as a state of version 2.
#[test]
fn a_region_of_version_2_is_read_as_it_was_written() {
    let recorded = Recorded::of(include_str!("region-v2.txt"));
    let region = recorded.region.clone();
    let bound = 64 * BLOCK_SIZE;
    assert_eq!(recorded.figures.2, bound);
    assert_eq!(region.words(), words_of(2, BLOCKS, records_for(bound)));
    assert_eq!(region.load(at::VERSION), 2);
    // Read as it is, with nothing finished: as the code of version 2
    // left it.
    let state = recorded.read_as_written();
    let f = state.figures();
    assert_eq!((f.holes, f.hole_chunks), (Holes::None, 0));
    assert_eq!(state.mark(), Some(marked(9)));
    // It goes on: taken up, cut 5's flush is the start's sync; cut 4 is
    // uploaded, and cut 5 is next, with its map.
    let mut state = state.take_up(*b"a later start...");
    assert!(state.release(4));
    assert_eq!(
        state.held().first().map(|c| (c.number, c.phase)),
        Some((5, Phase::Uploading))
    );
    assert_eq!(state.map(5), vec![1, 129]);
    assert_eq!(region.load(at::VERSION), 2, "still of version 2");
    assert_eq!(state.slice_from(5, 0, 10).map(|s| s.zeroes), Some(vec![]));
}

/// A region of version 3 (`state/region-v3.txt`) is read as it was
/// written: the same held cuts, the same reads of every block, holes
/// among them, and the same figures; and it goes on from there. A daemon
/// that is replaced leaves such a region to the next, so a change of the
/// code that moves a word needs a new version, and this file stays. The
/// defect (C1 of `docs/fip-0001-stage2-model.md`, §3.3): the hole set
/// put before the records, which every other test of the cut state
/// passed, as each reads what the same code wrote.
#[test]
fn a_region_of_version_3_is_read_as_it_was_written() {
    let recorded = Recorded::of(include_str!("region-v3.txt"));
    let region = recorded.region.clone();
    assert_eq!(recorded.figures.2, REFUSING_BOUND);
    assert_eq!(
        region.words(),
        words_of(3, BLOCKS, records_for(REFUSING_BOUND))
    );
    assert_eq!(region.load(at::VERSION), 3);
    let state = recorded.read_as_written();
    let holes = |state: &CutState<MemRegion>| {
        let f = state.figures();
        (f.holes, f.hole_chunks, state.whole_cuts_vouched())
    };
    assert_eq!(holes(&state), (Holes::Held, 8, true));
    assert_eq!(state.id(), *b"an earlier start");
    assert_eq!(state.mark(), Some(marked(9)));
    assert_eq!(state.newest_cut(), Some((marked(4), true)));
    for cut in state.held() {
        assert_eq!(cut.state, marked(cut.number));
    }
    // Each value of the word that says what the hole set is, and whether
    // the state vouches for its whole cuts.
    for (word, says) in [
        (0, (Holes::None, 8, false)),
        (2, (Holes::Dropped, 8, true)),
        (3, (Holes::None, 8, true)),
    ] {
        let mut other = region.snapshot();
        other.store(298, word);
        let state = CutState::view(other, SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state is read");
        assert_eq!(holes(&state), says, "the word {word}");
    }
    // It goes on: taken up, cut 4's flush is the start's sync, and cut 4
    // takes the map of cut 3, which waited. Cut 2 is uploaded, cut 4 is
    // next, and no cut reads by the hole set any more.
    let mut state = state.take_up(*b"a later start...");
    assert!(state.release(2));
    let held: Vec<(u64, u64, Phase)> = state
        .held()
        .iter()
        .map(|c| (c.number, c.lo, c.phase))
        .collect();
    assert_eq!(held, [(4, 2, Phase::Uploading)]);
    assert_eq!(state.map(4), [20, 33, 64, 130, 190]);
    assert_eq!(holes(&state), (Holes::Dropped, 8, true));
    assert_eq!((region.load(at::VERSION), region.load(298)), (3, 2));
}

/// A region of version 4 (`state/region-v4.txt`) is read as it was
/// written: all that version 3 holds, and the imports' note after it. The
/// defects: the note's words at another place, and its first word's top bit
/// not kept apart.
#[test]
fn a_region_of_version_4_is_read_as_it_was_written() {
    let note = [0b1001, 5, (1 << 63) | 9];
    let recorded = Recorded::of(include_str!("region-v4.txt"));
    let records = records_for(REFUSING_BOUND);
    assert_eq!(recorded.region.words(), words_of(4, BLOCKS, records));
    let state = recorded.read_as_written();
    let f = state.figures();
    assert_eq!((f.holes, f.hole_chunks), (Holes::Held, 8));
    assert_eq!(state.note(), Some(note));
    let state = state.take_up(*b"a later start...");
    assert_eq!(state.note(), Some(note), "taken up");

    // The state of version 3 of the same cuts, in a region that a start
    // made longer: read as version 3, and one of version 4 once it is taken
    // up, with no note until one is kept. Then the words are the same.
    let older = Recorded::of(include_str!("region-v3.txt"));
    let mut grown = MemRegion::new(recorded.region.words());
    for at in 0..older.region.words() {
        grown.store(at, older.region.load(at));
    }
    let view = || {
        CutState::view(grown.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state is read")
    };
    let mut state = view();
    state.set_note(note);
    assert_eq!(state.note(), None, "not taken up: no place for a note");
    let mut state = view().take_up(OWNER.start);
    assert_eq!((grown.load(at::VERSION), state.note()), (4, None));
    state.set_note(note);
    assert_eq!(state.note(), Some(note));
    for at in (0..2).chain(298..grown.words()) {
        assert_eq!(grown.load(at), recorded.region.load(at), "word {at}");
    }
    // A death at each store of the taking up leaves a state that the next
    // start reads, of the version before or of this one with no note.
    quiet_deaths();
    for death in 0..8 {
        let region = MemRegion::new(recorded.region.words());
        let mut to = region.clone();
        for at in 0..older.region.words() {
            to.store(at, older.region.load(at));
        }
        region.die_at(death);
        let state = CutState::view(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state is read");
        let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            state.take_up(OWNER.start);
        }));
        region.revive();
        assert!(died.is_err(), "store {death}");
        let state = CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state is read");
        assert_eq!(region.load(at::VERSION), 4, "store {death}");
        assert_eq!((state.note(), state.count()), (None, 4), "store {death}");
    }
}

/// A named region that holds a state of version 3, at that version's
/// length, is lengthened by the imports' note and kept, with every word as
/// it was and zeros after them. Were it made anew, the update of a daemon
/// would lose its cut state, and its held cuts with it. A file of version 3
/// at another length is made anew.
#[cfg(target_os = "linux")]
#[test]
fn a_named_region_of_version_3_is_lengthened() {
    let recorded = Recorded::of(include_str!("region-v3.txt"));
    let words = recorded.region.words();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("cuts");
    let hold = crate::inplace::HoldCuts {
        region: crate::inplace::CutRegion::Named(path.clone()),
        boot: BOOT,
        bound: Some(REFUSING_BOUND),
        intent_region: None,
        intent_header_sync: false,
    };
    let open = || Taken::open(&hold, SIZE, OWNER.volume, None, [9; 16]).expect("the region");
    let bytes: Vec<u8> = (0..words)
        .flat_map(|at| recorded.region.load(at).to_le_bytes())
        .collect();
    for (bytes, kept) in [(&bytes[..], true), (&bytes[..bytes.len() - 8], false)] {
        std::fs::write(&path, bytes).expect("the file");
        let taken = open();
        assert_eq!((taken.kept, taken.found_version), (kept, Some(3)));
        assert_eq!(taken.region.words(), words + 3);
        for at in 0..words + 3 {
            let want = if kept { recorded.region.load(at) } else { 0 };
            assert_eq!(taken.region.load(at), want, "word {at}");
        }
    }
}

/// A state begun in a region of a version 2 state's length is of
/// version 2, with no hole set whatever the image's holes; one begun
/// in a region of version 3's length is of version 3 and has the set, with
/// no place for the imports' note; and in one of this version's length it
/// has both.
#[test]
fn a_state_begun_in_a_region_of_version_2s_length_is_of_version_2() {
    let bound = 2 * BLOCK_SIZE;
    let region = MemRegion::new(words_of(2, BLOCKS, records_for(bound)));
    let state = CutState::begin_with(
        region.clone(),
        SIZE,
        bound,
        OWNER,
        Mutants(0),
        None,
        Some(&hole_ranges()),
    );
    assert_eq!(region.load(at::VERSION), 2);
    assert_eq!(state.figures().holes, Holes::None);
    let mut state = CutState::restore(region, SIZE, bound, OWNER, Mutants(0))
        .map_err(|(e, _)| e)
        .expect("read");
    let number = state.freeze(&marked(1), true);
    assert!((0..BLOCKS).all(|b| state.read(number, b) == Some(Read::Image)));

    for version in [3, VERSION] {
        let region = MemRegion::new(words_of(version, BLOCKS, records_for(bound)));
        let mut state = CutState::begin_with(
            region.clone(),
            SIZE,
            bound,
            OWNER,
            Mutants(0),
            None,
            Some(&hole_ranges()),
        );
        assert_eq!(region.load(at::VERSION), version);
        assert_eq!(state.figures().holes, Holes::Held);
        assert_eq!(state.note(), None);
        state.set_note([1, 2, 3]);
        assert_eq!(state.note(), (version == 4).then_some([1, 2, 3]));
    }
}

/// A state begun from an intent map, with only what it names counted as
/// changed, has no hole set whatever holes it is given: its first cut
/// is uploaded onto the newest committed cut, not as the whole volume.
#[test]
fn a_state_begun_from_an_intent_map_has_no_hole_set() {
    let bound = 2 * BLOCK_SIZE;
    let region = MemRegion::new(words_for(BLOCKS, records_for(bound)));
    let state = CutState::begin_with(
        region,
        SIZE,
        bound,
        OWNER,
        Mutants(0),
        Some(&[(0, 64)]),
        Some(&hole_ranges()),
    );
    assert_eq!(state.figures().holes, Holes::None);
}

/// The words of the state of version 2 in `state/region-v2.txt`.
fn region_v2_words() -> Vec<u64> {
    let mut words = Vec::new();
    for line in include_str!("region-v2.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let f: Vec<&str> = line.split(' ').collect();
        match f[0] {
            "len" => words = vec![0; f[1].parse().expect("a length")],
            "w" => {
                let at: usize = f[1].parse().expect("a word's place");
                words[at] = u64::from_str_radix(f[2], 16).expect("hex");
            }
            _ => {}
        }
    }
    words
}

/// Make the file at `path`, a named region that holds a state of this
/// version for a volume of `blocks` blocks with a bound of `bound` bytes,
/// what a daemon of version 2 would have there: without the hole set and
/// its word, which lie last, at that version's length.
#[cfg(target_os = "linux")]
pub(crate) fn make_version_2(path: &std::path::Path, blocks: u64, bound: u64) {
    let mut bytes = std::fs::read(path).expect("the region");
    let at = |word: usize| word * 8..word * 8 + 8;
    assert_eq!(bytes[at(at::VERSION)], VERSION.to_le_bytes());
    bytes[at(at::VERSION)].copy_from_slice(&2u64.to_le_bytes());
    bytes.truncate(words_of(2, blocks, records_for(bound)) * 8);
    std::fs::write(path, bytes).expect("the region");
}

/// A named region that holds a state of version 2, at that version's
/// length, is opened at its own length and kept, with every word as it
/// was, so that the start can take it up (M2.4e). A file of version 2 at
/// another length, and no file, are made at this version's length; the
/// version found is said either way.
#[cfg(target_os = "linux")]
#[test]
fn a_named_region_of_version_2_is_kept_at_its_own_length() {
    let old = region_v2_words();
    let bound = 64 * BLOCK_SIZE;
    let records = records_for(bound);
    assert_eq!(old.len(), words_of(2, BLOCKS, records));
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("cuts");
    let hold = crate::inplace::HoldCuts {
        region: crate::inplace::CutRegion::Named(path.clone()),
        boot: BOOT,
        bound: Some(bound),
        intent_region: None,
        intent_header_sync: false,
    };
    let open = || Taken::open(&hold, SIZE, OWNER.volume, None, [9; 16]).expect("the region");
    let bytes: Vec<u8> = old.iter().flat_map(|word| word.to_le_bytes()).collect();

    std::fs::write(&path, &bytes).expect("the file");
    let taken = open();
    assert!(taken.kept);
    assert_eq!(taken.found_version, Some(2));
    assert_eq!(taken.region.words(), old.len());
    for (at, &word) in old.iter().enumerate() {
        assert_eq!(taken.region.load(at), word, "word {at}");
    }
    drop(taken);

    std::fs::write(&path, &bytes[..bytes.len() - 8]).expect("the file");
    let taken = open();
    assert!(!taken.kept);
    assert_eq!(taken.found_version, Some(2));
    assert_eq!(taken.region.words(), words_for(BLOCKS, records));
    drop(taken);

    std::fs::remove_file(&path).expect("removed");
    let taken = open();
    assert!(!taken.kept);
    assert_eq!(taken.found_version, None);
    assert_eq!(taken.region.words(), words_for(BLOCKS, records));
}

// ---- rules that no other test held (FIP-0001's stage 2) ----
//
// Each test below was written for a defect that every other test passed,
// from the independent list of defects of FIP-0001's stage 2 (#395). The
// ids (CS...) are that list's.

/// A region for the states of these tests, of zeros.
fn refusing_region() -> MemRegion {
    MemRegion::new(words_for(BLOCKS, records_for(REFUSING_BOUND)))
}

/// A volume of zeros with no copies, that refuses none.
fn refusing_disk() -> Refusing {
    Refusing {
        disk: Disk {
            image: vec![0; BLOCKS as usize],
            copies: BTreeMap::new(),
        },
        refuse: false,
    }
}

/// A new state in `region`, whose first cut holds the whole volume.
fn begun_in(region: &MemRegion) -> CutState<MemRegion> {
    CutState::begin(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
}

/// Cut 1 of a new state, let go as uploaded.
fn first_uploaded(region: &MemRegion) -> (CutState<MemRegion>, Refusing) {
    let mut state = begun_in(region);
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    assert!(state.release(1));
    (state, refusing_disk())
}

/// Write `value` to `block` as the store does: the state is told first.
fn write_block(state: &mut CutState<MemRegion>, io: &mut Refusing, block: u64, value: u64) {
    state.change(block, 1, io).expect("the change");
    io.disk.image[block as usize] = value;
}

/// The content held cut `number` reads for `block`, which it must hold.
fn content_of(state: &CutState<MemRegion>, io: &Refusing, number: u64, block: u64) -> u64 {
    match state.read(number, block) {
        Some(Read::Image) => io.disk.image[block as usize],
        Some(Read::Copy(slot)) => io.disk.copies[&slot],
        Some(Read::Zero) => 0,
        read => panic!("cut {number}, block {block}: reads {read:?}"),
    }
}

/// Run `step` with the daemon lost at store `death` of it. Whether it
/// was: false where the step ends first.
fn lost_at(region: &MemRegion, death: u64, step: impl FnOnce()) -> bool {
    quiet_deaths();
    region.die_at(death);
    let done = catch_unwind(AssertUnwindSafe(step));
    region.revive();
    match done {
        Ok(()) => false,
        Err(payload) if payload.downcast_ref::<Lost>().is_some() => true,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// The daemon is lost at each store of `step` in turn, on what `prepare`
/// leaves in a new region: `after` is given the store, and the state as
/// the next start takes it up.
fn lost_at_each_store(
    prepare: impl Fn(&MemRegion) -> (CutState<MemRegion>, Refusing),
    step: impl Fn(&mut CutState<MemRegion>, &mut Refusing),
    after: impl Fn(u64, CutState<MemRegion>, Refusing),
) {
    for death in 0u64.. {
        let region = refusing_region();
        let (mut state, mut io) = prepare(&region);
        if !lost_at(&region, death, || step(&mut state, &mut io)) {
            assert!(death > 0, "the step stores nothing");
            return;
        }
        drop(state);
        let state = CutState::restore(region, SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state");
        after(death, state, io);
    }
}

/// The blocks that [`three_held`] writes, but for cut 1's.
const THREE_HELD_WRITES: [u64; 8] = [20, 30, 31, 32, 40, 50, 100, 170];

/// Write every block of [`THREE_HELD_WRITES`], then freeze six cuts, each
/// let go before the next, and write the blocks again while each is held:
/// the cut reads what they held at its instant. More cuts than there are maps, so
/// that each map is the open one at some time: a bit that an earlier use
/// left in one is a block that is not copied.
fn six_cuts_read_as_written(state: &mut CutState<MemRegion>, io: &mut Refusing, case: &str) {
    for block in THREE_HELD_WRITES {
        write_block(state, io, block, block);
    }
    for round in 1..=6u64 {
        let before = io.disk.image.clone();
        let cut = state.freeze(&marked(1000 + round), true);
        state.flushed(cut);
        for block in THREE_HELD_WRITES {
            write_block(state, io, block, round * 1000 + block);
        }
        for block in THREE_HELD_WRITES {
            assert_eq!(
                content_of(state, io, cut, block),
                before[block as usize],
                "{case}: cut {cut}, block {block}"
            );
        }
        assert!(state.release(cut));
    }
}

/// Cuts of large numbers read as the volume was at their instants, and
/// name the cut that each is built on: over the edge of 16 bits, reached
/// in under four days at a cut every five seconds, and up to the most
/// cuts that a state is meant to make, 2^31. Making them would take too
/// long, so the count is stored as it is after `made` cuts, all let go.
/// CS008, CS009 and CS010: a cut's `lo`, a record's epochs, or the count
/// kept in fewer bits.
#[test]
fn cuts_of_large_numbers_read_as_the_volume_at_their_instants() {
    for made in [(1 << 16) - 3, (1 << 31) - 4] {
        let mut region = refusing_region();
        let (state, mut io) = first_uploaded(&region);
        let open = open_map(&region);
        drop(state);
        region.store(at::COUNT, made | (open << OPEN_SHIFT));
        region.store(at::OPEN_LO, made);
        let mut state = CutState::restore(region, SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state");
        for number in made + 1..=made + 4 {
            write_block(&mut state, &mut io, 5, number);
            assert_eq!(state.freeze(&marked(number), true), number);
            state.flushed(number);
            // The cut being uploaded and the one that waits.
            for held in state.held() {
                assert_eq!(held.lo, held.number - 1, "cut {}", held.number);
            }
            write_block(&mut state, &mut io, 5, 0);
            for held in state.held() {
                assert_eq!(content_of(&state, &io, held.number, 5), held.number);
            }
            if state.held().len() == 2 {
                assert!(state.release(number - 1));
            }
        }
    }
}

/// A state begun over one that is not taken up is the state begun in a
/// region of zeros, word for word: nothing of the old one stays in a
/// map or among the records. Its cuts then read as written. CS011: only
/// the header made zero.
#[test]
fn a_state_begun_over_another_keeps_nothing_of_it() {
    let region = refusing_region();
    let (mut old, mut io) = three_held(&region);
    // Copies for the held cuts, so that there are records too.
    for block in THREE_HELD_WRITES {
        write_block(&mut old, &mut io, block, 1);
    }
    assert!(old.figures().copied > 0);
    drop(old);
    let mut io = refusing_disk();
    six_cuts_read_as_written(&mut begun_in(&region), &mut io, "begun over a state");

    drop(begun_in(&region));
    let fresh = refusing_region();
    drop(begun_in(&fresh));
    for at in 0..region.words() {
        assert_eq!(region.load(at), fresh.load(at), "word {at}");
    }
}

/// A daemon lost at any store of a begin from the regions that an intent
/// map names leaves no state to take up, or one whose first cut holds
/// all of them. CS023: the regions put in the open map after the magic.
#[test]
fn a_daemon_lost_inside_a_begin_from_an_intent_map_leaves_every_region_or_no_state() {
    let changed = [(0, 64), (128, 64)];
    let mut deaths = 0;
    loop {
        let region = refusing_region();
        let begin = || {
            drop(CutState::begin_with(
                region.clone(),
                SIZE,
                REFUSING_BOUND,
                OWNER,
                Mutants(0),
                Some(&changed),
                None,
            ));
        };
        let lost = lost_at(&region, deaths, begin);
        let found = CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0));
        assert!(lost || found.is_ok(), "a begin that ended leaves a state");
        if let Ok(mut state) = found {
            let cut = state.freeze(&marked(1), true);
            let held: Vec<u64> = (0..64).chain(128..192).collect();
            assert_eq!(state.map(cut), held, "a death at store {deaths}");
        }
        if !lost {
            break;
        }
        deaths += 1;
    }
    assert!(deaths > 0);
}

/// A death while a mark is replaced leaves the old mark or the new one,
/// whole. CS057: the new one written over the old; CS058: the slot
/// chosen before it is written.
#[test]
fn a_death_while_a_mark_is_replaced_leaves_the_old_or_the_new() {
    // Both slots are written before the mark is replaced.
    let prepare = |region: &MemRegion| {
        let mut state = begun_in(region);
        state.set_mark(Some(&marked(1)));
        state.set_mark(Some(&marked(2)));
        (state, refusing_disk())
    };
    lost_at_each_store(
        prepare,
        |state, _| state.set_mark(Some(&marked(3))),
        |death, state, _| {
            let mark = state.mark();
            assert!(
                mark == Some(marked(2)) || mark == Some(marked(3)),
                "a death at store {death}: {mark:?}"
            );
        },
    );
}

/// A death in the freeze of a marked group leaves the group marked or
/// cut: an acknowledged group is in no moment in neither. The cut before
/// it is gone, so that the start finds no held cut that says which is
/// the newest. CS063: the newest cut's state stored before the count, so
/// that the start takes the mark for a cut's.
#[test]
fn a_death_in_a_freeze_leaves_the_group_marked_or_cut() {
    let prepare = |region: &MemRegion| {
        let (mut state, io) = first_uploaded(region);
        state.set_mark(Some(&marked(2)));
        (state, io)
    };
    lost_at_each_store(
        prepare,
        |state, _| {
            state.freeze(&marked(2), true);
        },
        |death, state, _| {
            let cut = state.held().iter().any(|cut| cut.state == marked(2));
            assert!(
                cut || state.mark() == Some(marked(2)),
                "a death at store {death}: held {:?}, mark {:?}",
                state.held(),
                state.mark()
            );
        },
    );
}

/// A freeze takes the mark of its own state and leaves any other: of a
/// newer group, applied while the flush waited (CS066), and of the same
/// group with another root, as after a rewind (CS067).
#[test]
fn a_freeze_leaves_the_mark_of_another_state() {
    let same_group = State {
        txg: marked(1).txg,
        root: [7; ROOT_WORDS],
    };
    for newer in [marked(9), same_group] {
        let mut state = begun_in(&refusing_region());
        state.set_mark(Some(&newer));
        state.freeze(&marked(1), true);
        assert_eq!(state.mark(), Some(newer));
    }
    let mut state = begun_in(&refusing_region());
    state.set_mark(Some(&marked(1)));
    state.freeze(&marked(1), true);
    assert_eq!(state.mark(), None);
}

/// A cut says whether it opens as itself as its freeze was told, and so
/// does the newest cut's record, also after a death at any store of the
/// freeze: cut 2 does not, in the slot of cut 1, which did, and the other
/// way round. A publish offers only a cut that does. CS101: stored after
/// the count (and CS061 and CS103: stored wrong or not at all).
#[test]
fn a_cut_says_whether_it_opens_as_itself_after_a_death_in_its_freeze() {
    for itself in [false, true] {
        let prepare = |region: &MemRegion| {
            let mut state = begun_in(region);
            state.freeze(&marked(1), !itself);
            state.flushed(1);
            assert!(state.release(1));
            (state, refusing_disk())
        };
        let check = |state: &CutState<MemRegion>, case: &str| {
            assert_eq!(state.held()[0].itself, itself, "{case}: the cut");
            assert_eq!(
                state.newest_cut(),
                Some((marked(2), itself)),
                "{case}: the newest"
            );
        };
        lost_at_each_store(
            prepare,
            |state, _| {
                state.freeze(&marked(2), itself);
            },
            |death, state, _| {
                if state.count() == 2 {
                    check(&state, &format!("a death at store {death}"));
                }
            },
        );
        let (mut state, _) = prepare(&refusing_region());
        state.freeze(&marked(2), itself);
        check(&state, "no death");
    }
}

/// The next cut is built on the last cut released, also where newer cuts
/// were let go in between and gave the open map their blocks: the cut's
/// `lo` is that cut's number and not the newest one's. CS126.
#[test]
fn the_cut_after_newer_ones_went_is_built_on_the_one_released() {
    let (mut state, mut io) = three_held(&refusing_region());
    io.refuse = true;
    // Cut 3 needs block 32's copy: cuts 3 and 4 go.
    state.change(32, 1, &mut io).expect("the change goes on");
    assert!(state.release(2));
    assert!(state.held().is_empty());
    let cut = state.freeze(&marked(5), true);
    assert_eq!((cut, state.held()[0].lo), (5, 2));
    assert_eq!(state.map(cut), [30, 31, 32, 40, 50, 100, 170]);
}

/// A death while a mismatch on a `cache` volume counts its present
/// blocks leaves a next cut that is no whole one, or that holds every
/// present block. CS157: the epoch marked as whole before the blocks are
/// in the open map.
#[test]
fn a_death_while_a_mismatch_counts_the_present_blocks_leaves_none_out() {
    let prepare = |region: &MemRegion| {
        let (mut state, io) = first_uploaded(region);
        state.hold_present_only(true);
        (state, io)
    };
    lost_at_each_store(
        prepare,
        |state, _| {
            state.abandon_all_present(&[(10, 5), (130, 2)]);
        },
        |death, mut state, _| {
            state.hold_present_only(true);
            let cut = state.freeze(&marked(2), true);
            if state.is_whole_cut(cut) {
                assert_eq!(
                    state.map(cut),
                    [10, 11, 12, 13, 14, 130, 131],
                    "a death at store {death}"
                );
            }
        },
    );
}

/// After a death while a cut takes the map of the one it replaces, each
/// held cut has one map again, and the maps left are clean: the cuts
/// that follow read as written. CS169: the start leaves the move
/// unfinished, so the cut keeps two maps, and its release clears one.
#[test]
fn a_death_while_a_cut_takes_a_map_leaves_the_maps_after_it_clean() {
    lost_at_each_store(
        three_held,
        |state, _| state.flushed(4),
        |death, mut state, mut io| {
            let case = format!("a death at store {death}");
            while let Some(cut) = state.held().first().map(|cut| cut.number) {
                assert!(state.release(cut), "{case}: cut {cut} is uploaded");
            }
            six_cuts_read_as_written(&mut state, &mut io, &case);
        },
    );
}

/// A block written again after the newer cuts were let go, whose blocks
/// the open map then holds, is not copied a second time for the cut
/// still held: the cut reads the content of its instant, now and after
/// a start. CS202: the block, already in the open map, is copied again,
/// with the newer content.
#[test]
fn a_block_written_again_after_newer_cuts_went_is_not_copied_anew() {
    let region = refusing_region();
    let (mut state, mut io) = first_uploaded(&region);
    for number in 2..=3 {
        write_block(&mut state, &mut io, 20, number * 10);
        write_block(&mut state, &mut io, 60 + number, number);
        assert_eq!(state.freeze(&marked(number), true), number);
        state.flushed(number);
    }
    // Cut 2 is being uploaded, with a copy of block 20. The copy of
    // block 63 cannot be made: cut 3 goes.
    io.refuse = true;
    state.change(63, 1, &mut io).expect("the change goes on");
    io.refuse = false;
    let held: Vec<u64> = state.held().iter().map(|cut| cut.number).collect();
    assert_eq!(held, [2]);
    write_block(&mut state, &mut io, 20, 40);
    assert_eq!(content_of(&state, &io, 2, 20), 20);
    drop(state);
    let state = CutState::restore(region, SIZE, REFUSING_BOUND, OWNER, Mutants(0))
        .map_err(|(e, _)| e)
        .expect("the state");
    assert_eq!(content_of(&state, &io, 2, 20), 20, "after a start");
}

/// A death while the cuts that need a copy that failed are let go: the
/// write is issued again, copies work again, and a cut that is still
/// held and holds the block reads what the block held before the write.
/// CS229: the block's bit set before the cuts go, so that the write
/// issued again makes no copy.
#[test]
fn a_death_while_the_cuts_that_need_a_failed_copy_go_leaves_the_others_right() {
    let prepare = |region: &MemRegion| {
        let (state, mut io) = three_held(region);
        io.disk.image[32] = 1032;
        io.refuse = true;
        (state, io)
    };
    lost_at_each_store(
        prepare,
        |state, io| state.change(32, 1, io).expect("the change goes on"),
        |death, mut state, mut io| {
            io.refuse = false;
            write_block(&mut state, &mut io, 32, 7);
            for cut in state.held() {
                if state.map(cut.number).contains(&32) {
                    assert_eq!(
                        content_of(&state, &io, cut.number, 32),
                        1032,
                        "a death at store {death}: cut {}",
                        cut.number
                    );
                }
            }
        },
    );
}

/// The cuts that `state` holds are as `instants` has them: a cut's map is
/// the blocks written in its epochs, and each reads the content of the
/// cut's instant. `instants` has the blocks of each epoch, and the image
/// at the cut that ended it.
fn held_cuts_read_right(
    state: &CutState<MemRegion>,
    io: &Refusing,
    instants: &BTreeMap<u64, (Vec<u64>, Vec<u64>)>,
    case: &str,
) {
    for cut in state.held() {
        let blocks: BTreeSet<u64> = instants
            .range(cut.lo + 1..=cut.number)
            .flat_map(|(_, (blocks, _))| blocks.iter().copied())
            .collect();
        let what = format!("{case}: cut {} of lo {}", cut.number, cut.lo);
        assert!(
            state.map(cut.number).into_iter().eq(blocks.clone()),
            "{what}"
        );
        for block in blocks {
            assert_eq!(
                content_of(state, io, cut.number, block),
                instants[&cut.number].1[block as usize],
                "{what}, block {block}"
            );
        }
    }
}

/// The daemon is lost in the abandoning of the cut being uploaded, and
/// once more at each store of the start that follows: each held cut has
/// the blocks of its epochs and reads as at its instant, at the second
/// death and after a third start. CS088: a start that finds a taking
/// under way moves the map before it lets the donor go, so that a second
/// death leaves the donor held with its map moved away.
#[test]
fn a_second_death_in_the_start_after_an_abandoning_leaves_every_cut_right() {
    let mut instants = BTreeMap::new();
    let mut second_deaths = 0;
    for first in 0u64.. {
        let region = refusing_region();
        let (mut state, mut io) = first_uploaded(&region);
        // Cut 2 is being uploaded and cut 3 waits; block 20 is in both.
        for (number, blocks) in [(2, vec![20]), (3, vec![20, 30, 100, 170])] {
            for &block in &blocks {
                write_block(&mut state, &mut io, block, number * 1000 + block);
            }
            assert_eq!(state.freeze(&marked(number), true), number);
            state.flushed(number);
            instants.insert(number, (blocks, io.disk.image.clone()));
        }
        for block in [20, 30, 100, 170] {
            write_block(&mut state, &mut io, block, 9000 + block);
        }
        held_cuts_read_right(&state, &io, &instants, "before the abandoning");
        if !lost_at(&region, first, || assert!(state.abandon_uploading(2))) {
            assert!(first > 0 && second_deaths > 0);
            return;
        }
        drop(state);
        let left = region.snapshot();
        for second in 0u64.. {
            let region = left.snapshot();
            let start = || {
                CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
                    .map_err(|(e, _)| e)
                    .expect("the state")
            };
            let lost = lost_at(&region, second, || drop(start()));
            let case = format!("deaths at store {first} and at store {second} of the start");
            let view = CutState::view(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
                .map_err(|(e, _)| e)
                .expect("the state");
            held_cuts_read_right(&view, &io, &instants, &case);
            held_cuts_read_right(&start(), &io, &instants, &format!("{case}, started again"));
            if !lost {
                break;
            }
            second_deaths += 1;
        }
    }
}

/// What a start leaves, but for the count of replaced cuts, which is of one
/// process: the held cuts with what each reads of every block, the count of
/// cuts, those given up, the copies, the mark and the newest cut.
fn left_by_a_start(state: &CutState<MemRegion>) -> impl PartialEq + std::fmt::Debug {
    let cuts: Vec<_> = state
        .held()
        .into_iter()
        .map(|cut| {
            let reads: Vec<_> = (0..BLOCKS)
                .map(|b| format!("{:?}", state.read(cut.number, b)))
                .collect();
            (
                cut.number,
                cut.lo,
                cut.phase,
                cut.itself,
                cut.state,
                state.map(cut.number),
                reads,
            )
        })
        .collect();
    let figures = state.figures();
    (
        cuts,
        state.count(),
        figures.abandoned,
        figures.copied,
        state.mark(),
        state.newest_cut(),
    )
}

/// A start that is lost at any of its stores changes nothing of what the
/// next one leaves: the same cuts with the same content, a cut that was
/// half given up counted once and only if it is gone, the same mark. So for a
/// daemon lost at any store of each operation that a start can have to
/// finish. It is what the order of a start's stores rests on.
#[test]
fn a_start_lost_at_any_store_leaves_the_next_one_to_finish_the_same() {
    type Step = fn(&mut CutState<MemRegion>, &mut Refusing);
    // Cut 2 is being uploaded, cut 3 waits, cut 4 is in its flush and the
    // group of cut 5 is marked. Each has a block of its own, and block 20.
    let prepare = |region: &MemRegion| {
        let (mut state, mut io) = first_uploaded(region);
        for number in 2..=4 {
            for block in [20, number * 30] {
                write_block(&mut state, &mut io, block, number * 1000 + block);
            }
            state.freeze(&marked(number), number % 2 == 0);
            if number < 4 {
                state.flushed(number);
            }
        }
        state.set_mark(Some(&marked(5)));
        for block in [20, 60] {
            write_block(&mut state, &mut io, block, 9000 + block);
        }
        (state, io)
    };
    let steps: [(&str, Step); 7] = [
        ("a freeze", |state, _| {
            state.freeze(&marked(5), true);
        }),
        ("a flush that completes", |state, _| state.flushed(4)),
        ("a flush that fails", |state, _| state.flush_failed(4)),
        ("a release", |state, _| assert!(state.release(2))),
        ("the abandoning of one", |state, _| {
            assert!(state.abandon_uploading(2));
        }),
        ("the abandoning of all", |state, _| {
            assert_eq!(state.abandon_all(), [2, 3, 4]);
        }),
        ("a refused copy", |state, io| {
            io.refuse = true;
            state.change(90, 1, io).expect("the change");
        }),
    ];
    for (name, step) in steps {
        let mut second_deaths = 0;
        for first in 0u64.. {
            let region = refusing_region();
            let (mut state, mut io) = prepare(&region);
            if !lost_at(&region, first, || step(&mut state, &mut io)) {
                assert!(first > 0 && second_deaths > 0, "{name}");
                break;
            }
            drop(state);
            let left = region.snapshot();
            let start = |region: MemRegion| {
                CutState::restore(region, SIZE, REFUSING_BOUND, OWNER, Mutants(0))
                    .map_err(|(e, _)| e)
                    .expect("the state")
            };
            let once = start(left.snapshot());
            let case = format!("{name}, a death at store {first}");
            if name == "the abandoning of one" {
                let held = once.held().iter().any(|cut| cut.number == 2);
                assert_eq!(once.figures().abandoned, u64::from(!held), "{case}");
            }
            for second in 0u64.. {
                let region = left.snapshot();
                let lost = lost_at(&region, second, || drop(start(region.clone())));
                assert_eq!(
                    left_by_a_start(&start(region)),
                    left_by_a_start(&once),
                    "{case} and at store {second} of the start"
                );
                if !lost {
                    break;
                }
                second_deaths += 1;
            }
        }
    }
}

/// A start is told that the volume is a `cache` one before it repairs the
/// state, and frees the copies that no cut of such a volume needs: a whole
/// cut there holds the blocks of its map and no other. The copy that the cut
/// does need stays, and so for a start lost at any store and the next one.
/// The state is one of a `complete` volume, made by hand: a `cache` volume's
/// store makes no copy that its cuts do not need.
#[test]
fn a_cache_volumes_start_frees_only_the_copies_that_no_cut_needs() {
    let region = refusing_region();
    let mut state = begun_in(&region);
    let mut io = refusing_disk();
    write_block(&mut state, &mut io, 30, 1030);
    state.freeze(&marked(1), true);
    state.flushed(1);
    for block in [20, 30] {
        write_block(&mut state, &mut io, block, 9000 + block);
    }
    assert_eq!(state.figures().copied, 2 * BLOCK_SIZE);
    drop(state);
    let start = |region: &MemRegion, cache: bool| {
        CutState::view(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state")
            .take_up_of(OWNER.start, cache)
    };
    let complete = start(&region.snapshot(), false);
    assert_eq!(complete.figures().copied, 2 * BLOCK_SIZE);
    assert_eq!(content_of(&complete, &io, 1, 20), 0);
    let mut deaths = 0;
    for death in 0u64.. {
        let region = region.snapshot();
        let lost = lost_at(&region, death, || drop(start(&region, true)));
        let state = start(&region, true);
        let case = format!("a death at store {death}");
        assert_eq!(state.figures().copied, BLOCK_SIZE, "{case}");
        assert_eq!(content_of(&state, &io, 1, 30), 1030, "{case}");
        assert_eq!(state.read(1, 20), Some(Read::Unchanged), "{case}");
        if !lost {
            break;
        }
        deaths += 1;
    }
    assert!(deaths > 0);
}

// The next eight are for defects of the design note's own list
// (`docs/fip-0001-stage2-model.md`, §3.4), named by the rule that each
// breaks (P...).

/// A region shorter than the state in it claims is refused, by a word
/// too, in both versions: past the end a region reads as 0, so copies
/// and holes would be missing unseen. One of the length claimed is read.
/// P4: the length not compared.
#[test]
fn a_region_shorter_than_its_state_claims_is_refused() {
    let records = records_for(REFUSING_BOUND);
    let restored = |region: &MemRegion| {
        CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map(drop)
            .map_err(|(e, _)| e)
    };
    for version in [OLDEST_READ, VERSION] {
        let words = words_of(version, BLOCKS, records);
        let mut whole = MemRegion::new(words);
        drop(begun_in(&whole));
        assert_eq!(whole.load(at::VERSION), version);
        assert_eq!(restored(&whole), Ok(()), "version {version}");

        let mut short = MemRegion::new(words - 1);
        for at in 0..words - 1 {
            short.store(at, whole.load(at));
        }
        assert!(
            matches!(restored(&short), Err(RegionError::Shape(_))),
            "version {version}, a word short"
        );
        whole.store(at::RECORDS, records as u64 + 1);
        assert!(
            matches!(restored(&whole), Err(RegionError::Shape(_))),
            "version {version}, a record more than there is room for"
        );
    }
}

/// A region that claims room for more records than any region has is
/// refused, whatever number stands there: also one whose double is no more
/// than a small number of 64 bits, so that the words that it takes come out
/// as few. P4: the words multiplied with nothing said of an overflow.
#[test]
fn a_region_that_claims_any_number_of_records_is_refused() {
    for version in OLDEST_READ..=VERSION {
        let words = words_of(version, BLOCKS, records_for(REFUSING_BOUND));
        let mut region = MemRegion::new(words);
        drop(begun_in(&region));
        for claimed in [1 << 62, 1 << 63, (1 << 63) + 1, u64::MAX / 2, u64::MAX] {
            region.store(at::RECORDS, claimed);
            let taken = CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0));
            assert!(
                matches!(taken, Err((RegionError::Shape(_), _))),
                "version {version}, {claimed} records"
            );
        }
    }
}

/// Each byte of the owner's three names counts: a state is refused by a
/// start that differs in one of them, and for that name. P47, CS041: half
/// of a name compared.
#[test]
fn an_owner_that_differs_in_any_byte_is_refused() {
    let region = refusing_region();
    drop(begun_in(&region));
    let asked = |owner: Owner| {
        CutState::restore(region.clone(), SIZE, REFUSING_BOUND, owner, Mutants(0))
            .map(drop)
            .map_err(|(e, _)| e)
    };
    assert_eq!(asked(OWNER), Ok(()));
    for byte in 0..16 {
        let (mut volume, mut boot, mut start) = (OWNER, OWNER, OWNER);
        volume.volume[byte] ^= 1;
        boot.boot[byte] ^= 0x10;
        start.start[byte] ^= 0x80;
        assert_eq!(asked(volume), Err(RegionError::Identity), "byte {byte}");
        assert_eq!(asked(boot), Err(RegionError::Boot), "byte {byte}");
        assert_eq!(asked(start), Err(RegionError::Start), "byte {byte}");
    }
}

/// A daemon lost at any store of a begin over a state of the same owner
/// leaves none to take up, but for the death before the first store. A
/// start's token is new each time, so no start of the daemon's would take
/// the old one up; the magic goes first all the same. P46, CS012: the old
/// magic stays while the rest is made zero.
#[test]
fn a_daemon_lost_inside_a_begin_leaves_nothing_of_a_state_before_it() {
    let mut deaths = 0;
    loop {
        let region = refusing_region();
        drop(three_held(&region));
        let lost = lost_at(&region, deaths, || drop(begun_in(&region)));
        let found = CutState::restore(region.clone(), SIZE, REFUSING_BOUND, OWNER, Mutants(0));
        let taken = found.map(|state| state.count()).map_err(|(e, _)| e);
        match (lost, deaths) {
            (true, 0) => assert_eq!(taken, Ok(4), "the state before, as it was"),
            (true, _) => assert_eq!(taken, Err(RegionError::Empty), "store {deaths}"),
            (false, _) => assert_eq!(taken, Ok(0)),
        }
        if !lost {
            break;
        }
        deaths += 1;
    }
    assert!(deaths > 1);
}

/// There is room for one record for each whole block of the bound, and for
/// one where the bound has none: a held cut can always have a copy made.
/// P48, CS007: a bound below a block leaves room for none.
#[test]
fn a_bound_below_a_block_has_room_for_one_record() {
    for (bound, records) in [
        (0, 1),
        (1, 1),
        (BLOCK_SIZE - 1, 1),
        (BLOCK_SIZE, 1),
        (2 * BLOCK_SIZE - 1, 1),
        (2 * BLOCK_SIZE, 2),
        (3 * BLOCK_SIZE + 1, 3),
    ] {
        assert_eq!(records_for(bound), records, "a bound of {bound} bytes");
    }
}

/// A start may give a smaller bound than the copies take that the held
/// cuts need. Then more slots are in use than the bound has, and still a
/// write that needs no copy lets no cut go: P45, a part of a change stops at
/// the bound only for a block that needs a copy. One that needs a copy does.
#[test]
fn a_write_that_needs_no_copy_lets_no_cut_go_under_a_smaller_bound() {
    let region = MemRegion::new(words_for(BLOCKS, records_for(BLOCK_SIZE)));
    let mut state = CutState::begin(region.clone(), SIZE, BLOCK_SIZE, OWNER, Mutants(0));
    let mut io = Counting::new(BLOCKS);
    assert_eq!(state.freeze(&marked(1), true), 1);
    state.flushed(1);
    state.change(0, 1, &mut io).expect("the change");
    assert_eq!(io.taken(), (vec![(0, 1)], vec![(0, 1)]));

    let Ok(state) = CutState::view(region, SIZE, BLOCK_SIZE - 1, OWNER, Mutants(0)) else {
        panic!("the region is refused");
    };
    let mut state = state.take_up(*b"a later start...");
    let held = |state: &CutState<MemRegion>| {
        let numbers: Vec<u64> = state.held().iter().map(|cut| cut.number).collect();
        (numbers, state.figures().abandoned)
    };
    assert_eq!(held(&state), (vec![1], 0));
    assert_eq!(state.figures().copied, BLOCK_SIZE, "over the bound");

    state.change(0, 1, &mut io).expect("the change");
    assert_eq!(held(&state), (vec![1], 0), "the block has its copy");
    assert_eq!(state.read(1, 0), Some(Read::Copy(0)));
    assert_eq!(io.taken(), (vec![], vec![]), "nothing is copied");

    state.change(1, 1, &mut io).expect("the change");
    assert_eq!(held(&state), (vec![], 1), "block 1 needs a copy");
}

/// A start gives a bound of two blocks to a state whose copies take two,
/// with slots free beyond it. A write that needs one more finds no room: the
/// oldest cut goes for it, whose copies they were, and only then is the copy
/// for the newest made. P11, P24: were the copy tried first, into a slot past
/// the bound, a refusal would cost the newest cut in the place of the oldest.
#[test]
fn past_a_smaller_bound_the_oldest_cut_goes_before_a_copy_is_tried() {
    let region = refusing_region();
    let (mut state, mut io) = first_uploaded(&region);
    let numbers = |state: &CutState<MemRegion>| -> Vec<u64> {
        state.held().iter().map(|cut| cut.number).collect()
    };
    for block in [10, 30, 50] {
        write_block(&mut state, &mut io, block, 2);
    }
    state.freeze(&marked(2), true);
    state.flushed(2);
    // Cut 2 reads blocks 30 and 50 by a copy, and cut 3 has its own.
    for block in [30, 50] {
        write_block(&mut state, &mut io, block, 3);
    }
    state.freeze(&marked(3), true);
    state.flushed(3);
    assert_eq!(
        (numbers(&state), state.figures().copied),
        (vec![2, 3], 2 * BLOCK_SIZE)
    );
    drop(state);

    let mut state = CutState::view(region, SIZE, 2 * BLOCK_SIZE, OWNER, Mutants(0))
        .map_err(|(e, _)| e)
        .expect("the state")
        .take_up(OWNER.start);
    let mut calls = Counting::new(BLOCKS);
    state.change(10, 1, &mut calls).expect("the change");
    let (reads, writes) = calls.taken();
    assert_eq!((reads.len(), writes.len()), (1, 1), "one copy is tried");
    assert_eq!((numbers(&state), state.figures().abandoned), (vec![3], 1));
    assert_eq!(state.figures().copied, BLOCK_SIZE);
    assert!(matches!(state.read(3, 10), Some(Read::Copy(_))));
}

/// Only the cut being uploaded is let go as uploaded. For the one that
/// waits, the one whose flush is under way, one already let go and one
/// never made, the answer is no, and nothing is stored. P23: any held
/// cut is let go.
#[test]
fn only_the_cut_being_uploaded_is_released() {
    let region = refusing_region();
    let (mut state, _) = three_held(&region);
    let (held, stores) = (state.held(), region.stores());
    for number in [1, 3, 4, 5] {
        assert!(!state.release(number), "cut {number}");
        assert_eq!(state.held(), held, "after the release of cut {number}");
    }
    assert_eq!(region.stores(), stores, "a refused release stored a word");
    assert!(state.release(2));
}

/// Only the cut being uploaded is abandoned for an upload that failed. For
/// any other number the answer is no, and nothing is stored. P55: the cut
/// that waits goes too (CS135).
#[test]
fn only_the_cut_being_uploaded_is_abandoned_for_its_upload() {
    let region = refusing_region();
    let (mut state, _) = three_held(&region);
    let (held, stores) = (state.held(), region.stores());
    for number in [1, 3, 4, 5] {
        assert!(!state.abandon_uploading(number), "cut {number}");
        assert_eq!(state.held(), held, "after the abandoning of cut {number}");
    }
    assert_eq!(
        region.stores(),
        stores,
        "a refused abandoning stored a word"
    );
    assert!(state.abandon_uploading(2));
    assert_eq!(state.figures().abandoned, 1);
}

/// A daemon lost while it lets go the cut being uploaded leaves copies
/// that no cut needs: the start frees them, so that they do not count
/// towards the bound, and keeps the one that the other cut reads. P28:
/// the start frees none.
#[test]
fn a_start_after_a_death_in_a_release_frees_the_copies_no_cut_needs() {
    // Blocks 20 and 21 are copied for cut 2, and block 20 for cut 3 too.
    let prepare = |region: &MemRegion| {
        let (mut state, mut io) = first_uploaded(region);
        for number in 2..=3 {
            write_block(&mut state, &mut io, 20, number * 10);
            write_block(&mut state, &mut io, 21 * (3 - number), number);
            assert_eq!(state.freeze(&marked(number), true), number);
            state.flushed(number);
        }
        for block in [20, 21] {
            write_block(&mut state, &mut io, block, 99);
        }
        assert_eq!(state.figures().copied, 3 * BLOCK_SIZE);
        (state, io)
    };
    lost_at_each_store(
        prepare,
        |state, _| assert!(state.release(2)),
        |death, state, io| {
            let held: Vec<u64> = state.held().iter().map(|cut| cut.number).collect();
            let copies = match held[..] {
                [2, 3] => 3,
                [3] => 1,
                _ => panic!("a death at store {death}: {held:?} held"),
            };
            assert_eq!(
                state.figures().copied,
                copies * BLOCK_SIZE,
                "a death at store {death}: {held:?} held"
            );
            assert_eq!(content_of(&state, &io, 3, 20), 30);
        },
    );
}

/// A daemon lost in a change, and the change made again by the next one,
/// as the kernel issues a write again: a block whose copy was recorded
/// before the death is not copied a second time, so each block has one
/// copy, whatever store the death came at. P6: a block that has its copy
/// is copied again.
#[test]
fn a_change_made_again_after_a_death_copies_each_block_once() {
    let blocks = [20, 21, 22];
    let prepare = |region: &MemRegion| {
        let (mut state, mut io) = first_uploaded(region);
        for block in blocks {
            write_block(&mut state, &mut io, block, 1000 + block);
        }
        assert_eq!(state.freeze(&marked(2), true), 2);
        state.flushed(2);
        (state, io)
    };
    lost_at_each_store(
        prepare,
        |state, io| state.change(20, 3, io).expect("the change"),
        |death, mut state, mut io| {
            state.change(20, 3, &mut io).expect("the change again");
            assert_eq!(
                state.figures().copied,
                3 * BLOCK_SIZE,
                "a death at store {death}"
            );
            for block in blocks {
                io.disk.image[block as usize] = 7;
                assert_eq!(content_of(&state, &io, 2, block), 1000 + block);
            }
        },
    );
}

// ---- the promotion's functions (P66, P67 and P69 of FIP-0001's stage 2) ----
//
// Each was written for a defect that every other test passed, planted
// alone in its function. No call leaves a cut held with the open epoch
// whole, which two of the rules speak of, so the tests make that state by
// hand.

/// Count the whole volume as changed in the open epoch, as a mismatch
/// does once no cut is held, here also with cuts held.
fn mark_the_open_epoch(state: &CutState<MemRegion>, region: &MemRegion) {
    region.clone().store(at::WHOLE, state.count() + 1);
}

/// The number of the open map of the state in `region`.
fn open_map(region: &MemRegion) -> u64 {
    region.load(at::COUNT) >> OPEN_SHIFT
}

/// The cut that [`CutState::whole_held`] names, which asks and stores
/// nothing.
fn named_whole(state: &CutState<MemRegion>, region: &MemRegion) -> Option<u64> {
    let stores = region.stores();
    let named = state.whole_held();
    assert_eq!(region.stores(), stores, "asking stored a word");
    named
}

/// The cut that a promotion waits for (P66): the held cut that counts the
/// whole volume; where only the open epoch does, the newest held; and
/// none where neither does, or no cut is held.
///
/// Defects in the second case: it is not looked at, so none is named; the
/// oldest held cut is named in the newest's place; a held cut is named
/// where the open epoch is not whole.
#[test]
fn the_newest_held_cut_is_named_where_only_the_open_epoch_is_whole() {
    let region = refusing_region();
    let (mut state, _) = three_held(&region);
    assert_eq!(
        named_whole(&state, &region),
        None,
        "cut 1 was the whole one"
    );
    mark_the_open_epoch(&state, &region);
    assert!([2, 3, 4].iter().all(|&cut| !state.is_whole_cut(cut)));
    assert_eq!(named_whole(&state, &region), Some(4), "of 2, 3 and 4");
    state.flushed(4);
    assert_eq!(named_whole(&state, &region), Some(4), "of 2 and 4");
    assert!(state.release(2));
    assert_eq!(named_whole(&state, &region), Some(4), "4 alone");
    assert!(state.release(4));
    assert_eq!(named_whole(&state, &region), None, "no cut is held");

    // The epoch is cut: from here on the held cut itself is whole, and
    // the ones after it are not.
    assert_eq!(state.freeze(&marked(5), true), 5);
    assert_eq!(named_whole(&state, &region), Some(5), "5 is whole");
    state.flushed(5);
    assert_eq!(state.freeze(&marked(6), true), 6);
    state.flushed(6);
    assert_eq!(named_whole(&state, &region), Some(5), "of 5 and 6");
    assert!(state.release(5));
    assert_eq!(named_whole(&state, &region), None, "6 is not whole");
}

/// The open map is filled only with no cut held and the open epoch whole
/// (P67). In every other state nothing is stored: a block put in the open
/// map under a held cut counts as copied for it, so the next write to it
/// makes no copy, and the cut reads what was written after its instant.
///
/// Defects: the map is filled with a cut held, where the open epoch is
/// whole or where a held cut is; or with no cut held where the open epoch
/// is not whole. CS331 to CS334: some blocks are left out, or the bits go
/// into another map.
#[test]
fn the_open_map_is_filled_only_with_no_cut_held_and_the_open_epoch_whole() {
    let stores_nothing = |state: &mut CutState<MemRegion>, region: &MemRegion, what: &str| {
        let stores = region.stores();
        state.hold_every_block_if_whole();
        assert_eq!(region.stores(), stores, "stored with {what}");
    };

    // A held cut that counts the whole volume, and an open epoch that
    // does not.
    let region = refusing_region();
    let (mut state, mut io) = (begun_in(&region), refusing_disk());
    write_block(&mut state, &mut io, 7, 70);
    let cut = state.freeze(&marked(1), true);
    stores_nothing(&mut state, &region, "a whole cut held");
    write_block(&mut state, &mut io, 7, 71);
    assert_eq!(content_of(&state, &io, cut, 7), 70);

    // No cut held, and the open epoch not whole.
    let region = refusing_region();
    let (mut state, _) = first_uploaded(&region);
    stores_nothing(&mut state, &region, "nothing whole");

    // Cuts held, and the open epoch whole.
    let region = refusing_region();
    let (mut state, mut io) = three_held(&region);
    let held = [(2, 20), (3, 31), (4, 40)];
    for (_, block) in held {
        io.disk.image[block as usize] = 1000 + block;
    }
    mark_the_open_epoch(&state, &region);
    stores_nothing(&mut state, &region, "cuts held and the open epoch whole");
    for (_, block) in held {
        write_block(&mut state, &mut io, block, 2000 + block);
    }
    for (cut, block) in held {
        assert_eq!(
            content_of(&state, &io, cut, block),
            1000 + block,
            "cut {cut} reads a write from after its instant"
        );
    }

    // With the cuts gone the same state is filled, and the next cut has
    // every block in its map. The map is asked for under a `cache`
    // volume's rules: a whole cut of a `complete` volume lists every
    // block, whatever its map holds.
    state.flushed(4);
    assert!(state.release(2) && state.release(4));
    state.hold_every_block_if_whole();
    let cut = state.freeze(&marked(5), true);
    state.hold_present_only(true);
    assert_eq!(state.map(cut), (0..BLOCKS).collect::<Vec<_>>());
}

/// A cut that took the map of the abandoned whole one counts the whole
/// volume in its place, though it is not the cut of the epoch marked: a
/// promotion waits for it too. CS321: only the cut of that very epoch is
/// found, so the promotion goes over a cut that leaves absent blocks to
/// its base.
#[test]
fn a_cut_that_took_the_whole_cuts_map_is_the_whole_one_held() {
    let region = refusing_region();
    let mut state = CutState::begin_present(
        region.clone(),
        SIZE,
        REFUSING_BOUND,
        OWNER,
        Mutants(0),
        &[(3, 2)],
    );
    let mut io = refusing_disk();
    for number in 1..=2 {
        write_block(&mut state, &mut io, 6 + number, number);
        assert_eq!(state.freeze(&marked(number), true), number);
        state.flushed(number);
        assert_eq!(named_whole(&state, &region), Some(1));
    }
    assert!(state.abandon_uploading(1));
    assert!(state.is_whole_cut(2));
    assert_eq!(named_whole(&state, &region), Some(2));
}

/// Once the open map is filled the next cut is still a whole one, names
/// every block under a `cache` volume's rules, and reads as at its
/// instant when the state is taken up as a `complete` volume's: in the
/// state's first epoch, after the whole cut was let go into the open
/// epoch, and after a mismatch with other cuts before it.
///
/// CS328: not filled after a whole cut was let go into the open epoch.
/// CS329: not filled after a mismatch. CS331, CS332: the first or the
/// last block left out. CS334: the blocks put in map 0.
#[test]
fn the_cut_after_the_open_map_is_filled_holds_every_block() {
    let present = [(3, 2)];
    for case in ["first epoch", "whole cut let go", "mismatch"] {
        let region = refusing_region();
        let mut state = CutState::begin_present(
            region.clone(),
            SIZE,
            REFUSING_BOUND,
            OWNER,
            Mutants(0),
            &present,
        );
        let mut io = refusing_disk();
        if case != "first epoch" {
            assert_eq!(state.freeze(&marked(1), true), 1);
            state.flushed(1);
        }
        match case {
            "whole cut let go" => assert!(state.abandon_uploading(1)),
            "mismatch" => {
                assert!(state.release(1));
                assert!(state.abandon_all_present(&present).is_empty());
            }
            _ => {}
        }
        for block in 0..BLOCKS {
            io.disk.image[block as usize] = 1000 + block;
        }
        state.hold_every_block_if_whole();
        let number = state.count() + 1;
        assert_eq!(state.freeze(&marked(number), true), number, "{case}");
        state.flushed(number);
        assert!(state.is_whole_cut(number), "{case}");
        assert_eq!(state.map(number), (0..BLOCKS).collect::<Vec<_>>(), "{case}");
        // Writes under the `cache` volume's rules, then the start as a
        // `complete` volume.
        for block in [0, 1, 5, BLOCKS - 1] {
            write_block(&mut state, &mut io, block, 1);
        }
        drop(state);
        let state = CutState::restore(region, SIZE, REFUSING_BOUND, OWNER, Mutants(0))
            .map_err(|(e, _)| e)
            .expect("the state");
        for block in 0..BLOCKS {
            assert_eq!(
                content_of(&state, &io, number, block),
                1000 + block,
                "{case}, block {block}"
            );
        }
    }
}

/// A state of version 2 vouches for no whole cut, whoever asks for it
/// (P69): it has no word to say so in, and nothing is stored. In this
/// version the word says what it was last told.
///
/// Defect: a state with no word counts as vouched, so that a start on a
/// `complete` volume keeps a cut that an older daemon promoted over
/// (`a_whole_cut_in_a_state_of_version_2_is_let_go_at_the_start`).
#[test]
fn a_state_of_version_2_vouches_for_no_whole_cut() {
    let records = records_for(REFUSING_BOUND);
    for (version, words) in [
        (2, words_of(2, BLOCKS, records)),
        (VERSION, words_for(BLOCKS, records)),
    ] {
        let region = MemRegion::new(words);
        let mut state = begun_in(&region);
        assert_eq!(region.load(at::VERSION), version);
        assert!(!state.whole_cuts_vouched(), "version {version}, begun");
        let cut = state.freeze(&marked(1), true);
        assert!(state.is_whole_cut(cut));
        for told in [true, true, false, false] {
            let stores = region.stores();
            let before = state.whole_cuts_vouched();
            state.vouch_whole_cuts(told);
            let says = version == VERSION && told;
            assert_eq!(
                (state.whole_cuts_vouched(), region.stores() - stores),
                (says, u64::from(says != before)),
                "version {version}, told {told}"
            );
        }
    }
}
