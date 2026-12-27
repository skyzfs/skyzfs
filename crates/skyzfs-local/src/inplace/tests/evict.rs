//! Eviction of a bounded `cache` volume (M3 notes, "M3.8: design note",
//! item 1, points 2, 3, 4 and 8; build step 4): a death at each write,
//! sync and punch of an eviction, then a power cut, keeps every block
//! (R9, R10) against a base that is not zeros; the candidate test; the
//! reference bits; the passes; the bound's hold; the fallback with the
//! uplink gone. Each rule has a planted defect that fails its test
//! ([`EvictMutants`]). The test build's kill points (step 4b, `serve
//! --kill-at-evict`) each fire once, at their operation of the Nth
//! eviction or punch, and a start after the kill keeps every block.
//! Step 5 adds the bound's hold let go by a release, a half-written group
//! over the share completed by the fallback, the writes after a
//! mismatch (point 9), and, with eviction not allowed and no cut held
//! (no check to come), writes past the bound and a release that lets a
//! held write go so.
//!
//! The tests' volume is 8 MiB, eight chunks: chunks 0 and 7 hold the
//! labels, and chunks 1 to 6 each have their first 64 blocks written
//! (256 KiB of N3's count each) and committed as cut 1, the base the
//! fetch reads from then on. The share is set white-box: the copies'
//! length is set to their bound, so that used is over the bound exactly
//! where the image is over its share.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use super::*;
use crate::fetch::{BaseContent, FakeControl, FakeFetch};
use crate::inplace::evict::EvictMutants;
use crate::inplace::hydrate::HydrateMutants;
use crate::inplace::{EvictPoint, Plant};
use crate::sim::{BySector, Fate, KeepAll};

/// The base's commit at the creation, and the commit cut 1 makes.
const COMMIT: [u8; 32] = [0xc0; 32];
const NEXT: [u8; 32] = [0xc1; 32];
/// The tests' boots.
const BOOT: [u8; 16] = *b"eviction's boot.";
const LATER: [u8; 16] = *b"a boot after it.";
/// The volume, in MiB and in blocks; a chunk, in blocks; N3's count of
/// a chunk of at most 64 blocks.
const VOLUME_MIB: u64 = 8;
const VOLUME_BLOCKS: u64 = VOLUME_MIB * 256;
const CHUNK: u64 = 256;
const COUNTED: u64 = 256 << 10;
/// The chunks the tests write, and how many blocks of each.
const WRITTEN: std::ops::RangeInclusive<u64> = 1..=6;
const WRITTEN_BLOCKS: u64 = 64;
/// The cut state's bound: larger than the tests' writes, so that no
/// cut is abandoned.
const CUT_BOUND: u64 = 1024 * BLOCK;
/// The I/O on the caller's thread: a halt falls at the same point of an
/// eviction every time.
const ON_CALLER: IoMode = OTHER_IO[1];
/// The cut recorded as pending before the base advances to `NEXT`.
const PENDING: PendingCut = PendingCut {
    cut: CommittedCut {
        state: [0x5a; 16],
        number: 1,
        group: 7,
    },
    token: Some(*b"the pending tokn"),
};

/// The base before any commit: no block of it is zeros, so a block read
/// from a hole is told from it.
fn base_block(block: u64, into: &mut [u8]) {
    for (i, byte) in into.iter_mut().enumerate() {
        *byte = (block as u8).wrapping_mul(29) ^ (i as u8) ^ 0x5a | 0x01;
    }
}

/// The blocks as object storage holds them at the newest commit: those
/// written before it, each filled with one byte, and the base's own
/// elsewhere.
#[derive(Clone, Default)]
struct Remote(Arc<Mutex<BTreeMap<u64, u8>>>);

impl Remote {
    fn content(&self) -> BaseContent {
        let remote = self.0.clone();
        Arc::new(move |block, into: &mut [u8]| {
            match remote.lock().expect("the remote").get(&block) {
                Some(&byte) => into.fill(byte),
                None => base_block(block, into),
            }
        })
    }

    /// A commit of `model`: what the volume holds.
    fn commit(&self, model: &BTreeMap<u64, u8>) {
        *self.0.lock().expect("the remote") = model.clone();
    }
}

/// What a test keeps of its volume: the disk, the cut state's region,
/// object storage, every block written (one byte each), and the I/O its
/// starts take.
struct Rig {
    disk: SimDisk,
    region: state::MemRegion,
    remote: Remote,
    model: BTreeMap<u64, u8>,
    io: IoMode,
}

impl Rig {
    /// Write `count` blocks from `first` with `byte`, and note them.
    fn write(&mut self, store: &mut InPlace<SimDisk>, id: u64, first: u64, count: u64, byte: u8) {
        let done = run(store, id, write_op(first, count, byte));
        assert!(done.result.is_ok(), "write {id}: {:?}", done.result);
        for block in first..first + count {
            self.model.insert(block, byte);
        }
    }

    /// Start on the rig's disk in `boot`: the open, the fetch from the
    /// rig's object storage, the start; acknowledging a failure where
    /// the start without refuses.
    fn start(&self, boot: [u8; 16]) -> Result<(InPlace<SimDisk>, FakeControl), String> {
        self.start_once(boot, false)
            .or_else(|_| self.start_once(boot, true))
    }

    fn start_once(
        &self,
        boot: [u8; 16],
        acknowledge: bool,
    ) -> Result<(InPlace<SimDisk>, FakeControl), String> {
        let options = OpenOptions {
            acknowledge_failure: acknowledge,
            io: self.io,
            read_ahead: Some(BLOCK),
            hold_cuts: Some(HoldCuts {
                region: CutRegion::Memory(self.region.clone()),
                boot,
                bound: Some(CUT_BOUND),
                intent_region: Some(super::cuts::TEST_INTENT_REGION),
                intent_header_sync: false,
            }),
            ..OpenOptions::default()
        };
        let lock = lock(&self.disk).map_err(|e| e.to_string())?;
        let mut opened =
            Opened::open(self.disk.clone(), lock, options).map_err(|(e, _)| e.to_string())?;
        let (fetch, control) = FakeFetch::new(self.remote.content());
        opened.serve_cache(Box::new(fetch), boot);
        let mut store = opened
            .start_with(None, Mutants(0))
            .map_err(|e| e.to_string())?;
        // Imported, and seen to go on (`tests/imports.rs`).
        store.as_if_imported();
        Ok((store, control))
    }

    /// Every block of the written chunks reads as the rig wrote it, or
    /// as object storage holds it (R9; R10 after a power cut).
    fn check(&self, store: &mut InPlace<SimDisk>, what: &str) -> Result<(), String> {
        for chunk in WRITTEN {
            for part in 0..CHUNK / 64 {
                let first = chunk * CHUNK + part * 64;
                let done = run(store, 90_000 + first, read_op(first, 64));
                if let Err(e) = done.result {
                    return Err(format!("{what}: the read of {first}: {e:?}"));
                }
                let got = done.buf.expect("a buffer").to_vec();
                for (i, block) in (first..first + 64).enumerate() {
                    let mut want = vec![0; BLOCK_USIZE];
                    match self.model.get(&block) {
                        Some(&byte) => want.fill(byte),
                        None => base_block(block, &mut want),
                    }
                    if got[i * BLOCK_USIZE..(i + 1) * BLOCK_USIZE] != want[..] {
                        return Err(format!("{what}: block {block} is not what it held"));
                    }
                }
            }
        }
        Ok(())
    }
}

fn read_op(block: u64, count: u64) -> Op {
    Op::Read {
        offset: block * BLOCK,
        buf: Buf::filled(count as usize, 0xEE),
    }
}

fn write_op(block: u64, count: u64, byte: u8) -> Op {
    Op::Write {
        offset: block * BLOCK,
        data: Buf::filled(count as usize, byte),
    }
}

/// Set the image's share of the bound to `share`, white-box: the bound
/// is the copies' bound, the state and the share, and the copies'
/// length is their bound.
pub(super) fn set_share(store: &mut InPlace<SimDisk>, share: u64) {
    let copies = state::default_bound(store.geometry.size_bytes());
    let (_, _, state) = store.used_by_kind().expect("a cache volume");
    store.copies_len = copies;
    store.cache.as_mut().expect("a cache volume").bound = Some(crate::volume::Bound {
        bytes: copies + state + share,
        dirty_data_max: 1 << 20,
    });
}

/// The share under which a pass that starts now evicts `k` chunks of
/// [`COUNTED`] bytes: 90 % of it lies half a chunk above the image less
/// `k` chunks.
fn share_for(store: &InPlace<SimDisk>, k: u64) -> u64 {
    let (image, _, _) = store.used_by_kind().expect("a cache volume");
    (image - k * COUNTED + COUNTED / 2) * 10 / 9
}

fn image(store: &InPlace<SimDisk>) -> u64 {
    store.used_by_kind().expect("a cache volume").0
}

/// Whether block `block` is present.
fn present(store: &InPlace<SimDisk>, block: u64) -> bool {
    store
        .present_runs(block, 1)
        .iter()
        .any(|&(first, count)| first <= block && block < first + count)
}

/// The chunks of `chunks` with a block present.
fn present_of(store: &InPlace<SimDisk>, chunks: impl IntoIterator<Item = u64>) -> Vec<u64> {
    chunks
        .into_iter()
        .filter(|&chunk| !store.present_runs(chunk * CHUNK, CHUNK).is_empty())
        .collect()
}

/// A new volume, with eviction's defects `ev` planted: chunks 1 to 6
/// written, cut 1 taken, committed as `NEXT` (object storage holds what
/// was written) and released. Eviction is not allowed yet, and the
/// share is far off.
fn committed(seed: u64, ev: u64) -> (Rig, InPlace<SimDisk>, FakeControl) {
    committed_io(seed, ev, ON_CALLER)
}

/// As [`committed`], on `io`.
fn committed_io(seed: u64, ev: u64, io: IoMode) -> (Rig, InPlace<SimDisk>, FakeControl) {
    let disk = SimDisk::new(seed);
    disk.set_write_unit(4096);
    disk.set_page_size(4096);
    disk.set_block_size(Some(4096));
    let config = VolumeConfig {
        volume: *b"a cache volume..",
        size_mib: VOLUME_MIB,
        base: Base::Empty,
        write_unit: 4096,
    };
    create_cache(&disk, &config, COMMIT).expect("a cache volume");
    let region = state::MemRegion::new(state::words_for(
        VOLUME_BLOCKS,
        state::records_for(CUT_BOUND),
    ));
    let mut rig = Rig {
        disk,
        region,
        remote: Remote::default(),
        model: BTreeMap::new(),
        io,
    };
    let (mut store, control) = rig.start(BOOT).expect("started");
    store.plant_eviction(ev);
    set_share(&mut store, 1 << 40);
    for chunk in WRITTEN {
        rig.write(
            &mut store,
            chunk,
            chunk * CHUNK,
            WRITTEN_BLOCKS,
            0x10 + chunk as u8,
        );
    }
    super::cuts::group(&mut store, 100, 7, 70);
    rig.remote.commit(&rig.model);
    commit(&mut store);
    assert_eq!(control.base(), Some(NEXT), "the fetch reads the new base");
    // The release's pass has ended, the image far under the share: the
    // next look arms the pass, as the share set later finds it.
    store.poll(&mut Vec::new());
    (rig, store, control)
}

/// Commit held cut 1 as `NEXT`: the pending cut, the advance, the
/// release.
fn commit(store: &mut InPlace<SimDisk>) {
    for change in [BaseChange::Pending(PENDING), BaseChange::Advance(NEXT)] {
        store.change_cache_base(change).expect("asked");
        store
            .cache_base_changed(true)
            .expect("under way")
            .expect("changed");
    }
    assert!(store.release_cut(1));
}

/// What a power cut leaves.
#[derive(Debug, Clone, Copy)]
enum Loss {
    /// Everything not synced is lost.
    All,
    /// Nothing is lost.
    Nothing,
    /// The image keeps everything (the punch), every other file loses
    /// what was not synced (the map's pages).
    MapOnly,
    /// Drawn from a seed, sector by sector.
    Seeded(u64),
}

fn power_cut(disk: &SimDisk, loss: Loss) {
    match loss {
        Loss::All => disk.power_cut(LoseAll),
        Loss::Nothing => disk.power_cut(KeepAll),
        Loss::MapOnly => disk.power_cut(BySector(|name: Option<&str>, _| {
            if name == Some(HOME_NAME) {
                Fate::Latest
            } else {
                Fate::Durable
            }
        })),
        Loss::Seeded(seed) => disk.power_cut(SeededCut::new(seed)),
    }
}

/// N1's list for an eviction: the machine halts after each write, sync
/// and punch of an eviction of two chunks (the map's pages, its sync,
/// each punch), or not at all; then a power cut of each kind, right
/// away, or after a death and a start in the same boot that serves.
/// Every start serves every block as written or as object storage
/// holds it. The eviction itself makes no store to the cut state's
/// region (its bits are in memory).
fn evict_cut_short(ev: u64) -> Result<(), String> {
    let losses = [Loss::All, Loss::Nothing, Loss::MapOnly, Loss::Seeded(0)];
    for halt in 0..40 {
        let mut whole = false;
        for (i, &loss) in losses.iter().enumerate() {
            let loss = match loss {
                Loss::Seeded(_) => Loss::Seeded(halt * 8 + i as u64),
                loss => loss,
            };
            for death_first in [false, true] {
                let what = format!("halted after {halt}, {loss:?}, a death first: {death_first}");
                let (rig, mut store, _control) = committed(300 + halt, ev);
                let share = share_for(&store, 2);
                set_share(&mut store, share);
                rig.disk.halt_after(halt);
                store.allow_cache_eviction(true);
                whole = !store.is_failed();
                if whole {
                    rig.disk.clear_faults();
                    let f = store.evict_figures();
                    if f.evicted != 2 || present_of(&store, WRITTEN) != [3, 4, 5, 6] {
                        return Err(format!(
                            "{what}: {f:?}, present {:?}",
                            present_of(&store, WRITTEN)
                        ));
                    }
                    rig.check(&mut store, &format!("{what}, the instance"))?;
                }
                drop(store);
                if death_first {
                    rig.disk.kill();
                    rig.disk.clear_faults();
                    let (mut store, _control) = rig.start(BOOT)?;
                    rig.check(&mut store, &format!("{what}, the same boot"))?;
                }
                power_cut(&rig.disk, loss);
                let (mut store, _control) = rig.start(LATER)?;
                rig.check(&mut store, &format!("{what}, after the cut"))?;
            }
        }
        if whole {
            return Ok(());
        }
    }
    Err("the eviction never ended".into())
}

#[test]
fn an_eviction_cut_short_anywhere_keeps_every_block() {
    evict_cut_short(0).unwrap_or_else(|e| panic!("{e}"));
}

/// The punch before the map's sync fails the test: a power cut that
/// keeps the punch and loses the page leaves the chunk present, holes.
#[test]
fn the_eviction_test_notices_a_punch_before_the_sync() {
    assert!(evict_cut_short(EvictMutants::PUNCH_BEFORE_SYNC).is_err());
}

/// What the disk had had when the kill hook fired: the map's writes
/// and syncs, and the bytes punched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Counts {
    map_writes: u64,
    map_syncs: u64,
    punched: u64,
}

fn counts(disk: &SimDisk) -> Counts {
    Counts {
        map_writes: disk.writes_of(PRESENT_NAME),
        map_syncs: disk.syncs_of(PRESENT_NAME),
        punched: disk.stats().deallocated,
    }
}

/// `serve --kill-at-evict POINT:N` (step 4b), on the store: the hook
/// armed at `point` with each N of `ns`, its kill a halt of the disk
/// (nothing after it lands, as after a `kill -9`). Two evictions run:
/// the first of two chunks (punches 1 and 2), the second of one (punch
/// 3). The hook fires once, in the eviction and at the operation the
/// point and N name, and says so; an N past the last eviction's never
/// fires, and both evictions end whole. Then a death, a start in the
/// same boot, a power cut of each kind and a start in a later boot:
/// every start reads every block as written or as object storage holds
/// it, against a base that is not zeros (R9; R10 after the cut).
fn kill_points(point: EvictPoint, ns: &[u64]) -> Result<(), String> {
    let losses = [Loss::All, Loss::Nothing, Loss::MapOnly, Loss::Seeded(0)];
    for &n in ns {
        for (i, &loss) in losses.iter().enumerate() {
            let loss = match loss {
                Loss::Seeded(_) => Loss::Seeded(n * 8 + i as u64),
                loss => loss,
            };
            let what = format!("{}:{n}, {loss:?}", point.name());
            killed_at(point, n, loss, 500 + n * 8 + i as u64)
                .map_err(|e| format!("{what}: {e}"))?;
        }
    }
    Ok(())
}

fn killed_at(point: EvictPoint, n: u64, loss: Loss, seed: u64) -> Result<(), String> {
    let (rig, mut store, _control) = committed(seed, 0);
    let fired: Arc<Mutex<Vec<(String, Counts)>>> = Arc::default();
    store.kill_at_evict(
        point,
        n,
        Box::new({
            let (disk, fired) = (rig.disk.clone(), fired.clone());
            move |said: &str| {
                fired
                    .lock()
                    .expect("the record")
                    .push((said.to_owned(), counts(&disk)));
                disk.halt_after(0);
            }
        }),
    );
    if store.kill_at_evict_armed() != Some((point, n)) {
        return Err(format!("armed {:?}", store.kill_at_evict_armed()));
    }
    // The first eviction: two chunks.
    let mut before = [counts(&rig.disk); 2];
    let share = share_for(&store, 2);
    set_share(&mut store, share);
    store.allow_cache_eviction(true);
    let in_first = fired.lock().expect("the record").len();
    if in_first == 0 {
        let f = store.evict_figures();
        if store.is_failed() || f.evicted != 2 {
            return Err(format!("the first eviction: {f:?}"));
        }
        // The second: one chunk.
        before[1] = counts(&rig.disk);
        let share = share_for(&store, 1);
        set_share(&mut store, share);
        store.allow_cache_eviction(true);
    }
    let fired = fired.lock().expect("the record").clone();
    // Which eviction the point and N name, and what the disk has had
    // in it by then: the map's pages written or not, its sync, the
    // chunks punched.
    let chunk_bytes = CHUNK * BLOCK;
    let (eviction, written, synced, punched) = match point {
        EvictPoint::Mark => (n, false, 0, 0),
        EvictPoint::Page => (n, true, 0, 0),
        EvictPoint::Sync => (n, true, 1, 0),
        EvictPoint::Punch if n <= 2 => (1, true, 1, n),
        EvictPoint::Punch => (2, true, 1, n - 2),
    };
    let punches_in = |e: u64| if e == 1 { 2 } else { 1 };
    if eviction > 2 || (point == EvictPoint::Punch && punched > punches_in(eviction)) {
        if !fired.is_empty() {
            return Err(format!("fired past the last eviction: {fired:?}"));
        }
        let f = store.evict_figures();
        if store.is_failed() || f.evicted != 3 {
            return Err(format!("the second eviction: {f:?}"));
        }
    } else {
        let [(said, at)] = &fired[..] else {
            return Err(format!("fired {fired:?}"));
        };
        if (in_first > 0) != (eviction == 1) {
            return Err(format!("fired in the wrong eviction: {said}"));
        }
        let from = before[eviction as usize - 1];
        let want = (written, synced, punched * chunk_bytes);
        let got = (
            at.map_writes > from.map_writes,
            at.map_syncs - from.map_syncs,
            at.punched - from.punched,
        );
        if got != want {
            return Err(format!(
                "fired at {got:?} (written, synced, bytes punched), not {want:?}: {said}"
            ));
        }
        let named = format!("{}:{n}: ", point.name());
        if !said.starts_with(&named) {
            return Err(format!("said {said:?}, not {named:?}"));
        }
    }
    // The death, a start in the same boot, the power cut, a start.
    drop(store);
    rig.disk.kill();
    rig.disk.clear_faults();
    let (mut store, _control) = rig.start(BOOT)?;
    rig.check(&mut store, "the same boot")?;
    drop(store);
    power_cut(&rig.disk, loss);
    let (mut store, _control) = rig.start(LATER)?;
    rig.check(&mut store, "after the cut")
}

#[test]
fn a_kill_at_mark_fires_at_the_nth_eviction_and_every_block_reads_back() {
    kill_points(EvictPoint::Mark, &[1, 2, 3]).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_kill_at_page_fires_at_the_nth_eviction_and_every_block_reads_back() {
    kill_points(EvictPoint::Page, &[1, 2, 3]).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_kill_at_sync_fires_at_the_nth_eviction_and_every_block_reads_back() {
    kill_points(EvictPoint::Sync, &[1, 2, 3]).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_kill_at_punch_fires_at_the_nth_punch_and_every_block_reads_back() {
    kill_points(EvictPoint::Punch, &[1, 2, 3, 4]).unwrap_or_else(|e| panic!("{e}"));
}

/// The candidate test (point 2), each rule on its own volume with the
/// share at 0, so that a pass evicts every candidate: nothing while
/// eviction is not allowed; never a label's chunk; never a chunk whose
/// intent region is named (written since the committed cut); never a
/// chunk with a request on it waiting (a read that waits for a fetch)
/// or in flight (a read held by the test hook); never a chunk of a held
/// cut not committed (the uplink gone, point
/// 8). Every block still reads as written.
fn candidates(ev: u64) -> Result<(), String> {
    // Not allowed: the pass finds no candidate and ends.
    let (rig, mut store, _control) = committed(401, ev);
    set_share(&mut store, 0);
    rig.check(&mut store, "not allowed")?;
    let f = store.evict_figures();
    if f.evicted != 0 || f.passes == 0 || f.on {
        return Err(format!("not allowed: {f:?}"));
    }
    drop(store);

    // Labels, and a chunk written since the cut.
    let (mut rig, mut store, _control) = committed(402, ev);
    rig.write(&mut store, 1, 3 * CHUNK, 1, 0x99);
    assert!(run(&mut store, 2, Op::Flush).result.is_ok());
    set_share(&mut store, 0);
    let labels: Vec<u64> = [0, VOLUME_BLOCKS - 1]
        .into_iter()
        .flat_map(|chunk_block| {
            let first = chunk_block / CHUNK * CHUNK;
            store
                .present_runs(first, CHUNK)
                .into_iter()
                .flat_map(|(first, count)| first..first + count)
        })
        .collect();
    if labels.is_empty() {
        return Err("no label block is present".into());
    }
    store.allow_cache_eviction(true);
    let f = store.evict_figures();
    if present_of(&store, WRITTEN) != [3] || f.on || f.evicted != 5 {
        return Err(format!(
            "a named chunk: present {:?}, {f:?}",
            present_of(&store, WRITTEN)
        ));
    }
    if let Some(block) = labels.iter().find(|&&block| !present(&store, block)) {
        return Err(format!("label block {block} evicted"));
    }
    rig.check(&mut store, "named")?;
    drop(store);

    // A read that waits for a fetch of an absent block of chunk 2.
    let (rig, mut store, control) = committed(403, ev);
    set_share(&mut store, 0);
    control.hold(true);
    store
        .submit(Request {
            id: RequestId(1),
            op: read_op(2 * CHUNK + 100, 1),
        })
        .expect("submitted");
    store.allow_cache_eviction(true);
    if present_of(&store, WRITTEN) != [2] {
        return Err(format!(
            "a request waiting: present {:?}",
            present_of(&store, WRITTEN)
        ));
    }
    control.hold(false);
    let mut done = Vec::new();
    assert!(until_done(&mut store, &mut done, 1), "the read ends");
    rig.check(&mut store, "a request waiting")?;
    drop(store);

    // A read of chunk 2 served from the image, held in flight (the test
    // hook), with no fetch under way: the fetch's own rule does not
    // cover it.
    let (rig, mut store, _control) = committed(405, ev);
    set_share(&mut store, 0);
    store.hold_one_read(2 * CHUNK * BLOCK, Duration::from_millis(50), None);
    store
        .submit(Request {
            id: RequestId(1),
            op: read_op(2 * CHUNK, 1),
        })
        .expect("submitted");
    if !store.holds_a_read() {
        return Err("the read is not held".into());
    }
    store.allow_cache_eviction(true);
    if present_of(&store, WRITTEN) != [2] {
        return Err(format!(
            "a request in flight: present {:?}",
            present_of(&store, WRITTEN)
        ));
    }
    let mut done = Vec::new();
    assert!(until_done(&mut store, &mut done, 1), "the read ends");
    rig.check(&mut store, "a request in flight")?;
    drop(store);

    // The uplink gone: cut 2 held, never committed, holds chunk 4's
    // new blocks; chunk 5's are written after it.
    let (mut rig, mut store, _control) = committed(404, ev);
    store.allow_cache_eviction(true);
    rig.write(&mut store, 1, 4 * CHUNK + 64, 8, 0x44);
    super::cuts::group(&mut store, 10, 8, 80);
    rig.write(&mut store, 20, 5 * CHUNK + 64, 8, 0x55);
    assert!(run(&mut store, 21, Op::Flush).result.is_ok());
    set_share(&mut store, 0);
    store.allow_cache_eviction(true);
    if present_of(&store, WRITTEN) != [4, 5] {
        return Err(format!(
            "a held cut: present {:?}",
            present_of(&store, WRITTEN)
        ));
    }
    rig.check(&mut store, "a held cut")?;
    Ok(())
}

/// A `cache` volume whose pool was rewound: the release of the rewind's
/// whole cut clears the regions, though the newest cut is in a fall, so
/// that eviction goes on. Kept named until the pool is past the abandoned
/// top, as on a `complete` volume, no chunk could be evicted, and a
/// volume at its bound would hold the very writes that take it there.
#[test]
fn a_rewound_cache_volume_evicts_after_its_whole_cut() {
    let (rig, mut store, _control) = committed(406, 0);
    super::cuts::group(&mut store, 10, 12, 120);
    assert!(store.release_cut(2));
    super::cuts::group(&mut store, 20, 8, 81);
    assert_eq!(store.discard_figures().rewinds, 1);
    let regions = store.intent_figures().expect("an intent map").named;
    assert!(regions > 1, "every region is named at the rewind");
    assert!(store.release_cut(3));
    let figures = store.intent_figures().expect("an intent map");
    assert_eq!(figures.named, 0, "cleared at the release");
    set_share(&mut store, 0);
    store.allow_cache_eviction(true);
    assert_eq!(present_of(&store, WRITTEN), []);
    rig.check(&mut store, "rewound").expect("as written");
}

#[test]
fn only_a_candidate_is_evicted() {
    candidates(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_candidate_test_notices_each_defect_of_the_rule() {
    for ev in [
        EvictMutants::NOT_ALLOWED_EVICTED,
        EvictMutants::LABEL_EVICTED,
        EvictMutants::NAMED_EVICTED,
        EvictMutants::IN_FLIGHT_EVICTED,
        EvictMutants::HELD_CUTS_EVICTED,
    ] {
        assert!(candidates(ev).is_err(), "mutant {ev:#x} not noticed");
    }
}

/// A read served from the image, a write and a fill each set the
/// reference bit of their chunk (point 2), and nothing else does: here
/// a read of chunk 1, a write into chunk 2, and the channel's read of
/// an absent block of chunk 3, whose fill alone touches it.
fn ref_bits(ev: u64) -> Result<(), String> {
    let (_rig, mut store, _control) = committed(501, ev);
    store
        .clock_mut()
        .expect("a cache volume")
        .clear_referenced();
    let bits = |store: &InPlace<SimDisk>| -> Vec<u64> {
        (0..VOLUME_BLOCKS / CHUNK)
            .filter(|&chunk| store.referenced(chunk))
            .collect()
    };
    if !bits(&store).is_empty() {
        return Err(format!("cleared: {:?}", bits(&store)));
    }
    assert!(run(&mut store, 1, read_op(CHUNK, 1)).result.is_ok());
    assert!(run(&mut store, 2, write_op(2 * CHUNK, 1, 0x22))
        .result
        .is_ok());
    let mut buf = Buf::zeroed(1);
    let began = std::time::Instant::now();
    while store.read_volume(3 * CHUNK + 100, &mut buf).ok() != Some(true) {
        if began.elapsed() > Duration::from_secs(10) {
            return Err("the channel's read never ended".into());
        }
        let mut done = Vec::new();
        store.wait(&mut done, Duration::from_millis(5));
    }
    if bits(&store) != [1, 2, 3] {
        return Err(format!("set: {:?}", bits(&store)));
    }
    Ok(())
}

#[test]
fn a_read_a_write_and_a_fill_set_the_reference_bit() {
    ref_bits(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_reference_test_notices_each_bit_left_unset() {
    for ev in [
        EvictMutants::NO_REF_ON_READ,
        EvictMutants::NO_REF_ON_WRITE,
        EvictMutants::NO_REF_ON_FILL,
    ] {
        assert!(ref_bits(ev).is_err(), "mutant {ev:#x} not noticed");
    }
}

/// The passes (point 3). Every candidate's bit is set (each was
/// written): the first turn only clears them, and the pass goes on to
/// evict in slot order (the chunk's own slot) down to 90 % of the share
/// and no further, two chunks; the candidates' bytes at the whole turn
/// are the status's `cache_evictable`. The hand keeps its place: a
/// second pass evicts the chunk after the last one evicted, passing
/// chunk 1, filled again since (its bit set); a third evicts the next,
/// not chunk 1, whose bit the second cleared.
fn passes(ev: u64) -> Result<(), String> {
    let (rig, mut store, _control) = committed(601, ev);
    let share = share_for(&store, 2);
    set_share(&mut store, share);
    store.allow_cache_eviction(true);
    let f = store.evict_figures();
    let stop = share / 100 * 90;
    if (f.evicted, f.passes, f.on) != (2, 2, false)
        || present_of(&store, WRITTEN) != [3, 4, 5, 6]
        || image(&store) > stop
    {
        return Err(format!(
            "the first pass: {f:?}, present {:?}",
            present_of(&store, WRITTEN)
        ));
    }
    if f.evictable != 6 * COUNTED {
        return Err(format!("evictable: {f:?}"));
    }
    // Chunk 1 is filled again.
    let mut buf = Buf::zeroed(1);
    let began = std::time::Instant::now();
    while store.read_volume(CHUNK, &mut buf).ok() != Some(true) {
        if began.elapsed() > Duration::from_secs(10) {
            return Err("the channel's read never ended".into());
        }
        let mut done = Vec::new();
        store.wait(&mut done, Duration::from_millis(5));
    }
    // Its marks firm: a tentative mark is no candidate.
    assert!(run(&mut store, 1, Op::Flush).result.is_ok());
    for (pass, gone) in [(2, 3), (3, 4)] {
        let share = share_for(&store, 1);
        set_share(&mut store, share);
        store.allow_cache_eviction(true);
        if present(&store, gone * CHUNK) || !present(&store, CHUNK) {
            return Err(format!(
                "pass {pass}: present {:?}",
                present_of(&store, WRITTEN)
            ));
        }
    }
    rig.check(&mut store, "the passes")?;
    Ok(())
}

#[test]
fn a_pass_clears_then_evicts_down_to_90_percent_from_where_the_hand_stopped() {
    passes(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_pass_test_notices_each_defect_of_the_passes() {
    for ev in [
        EvictMutants::STOPS_WITHOUT_EVICTION,
        EvictMutants::PAST_TARGET,
        EvictMutants::HAND_FROM_START,
    ] {
        assert!(passes(ev).is_err(), "mutant {ev:#x} not noticed");
    }
}

/// Wait, for at most a second, until request `id` is among `done`.
fn answered(store: &mut InPlace<SimDisk>, done: &mut Vec<Completion>, id: u64) -> bool {
    let began = std::time::Instant::now();
    while !done.iter().any(|c| c.id.0 == id) {
        if began.elapsed() > Duration::from_secs(1) {
            return false;
        }
        store.wait(done, Duration::from_millis(5));
    }
    true
}

/// The bound's hold (point 4, check 4.3): cut 2 held for upload and
/// the driver's check of it to come, the image just under 95 % of its
/// share and no pass on, a write of 128 new blocks of chunk 6 would
/// take used past the bound, and its two regions are within the share.
/// With eviction allowed it is held, wakes a pass, and goes on at the
/// punch that makes room. While eviction is not allowed it stays held,
/// shown as the bound's, through the timer's turns, for the uploader's
/// check of cut 2 is to come, and goes on once it is allowed.
fn bound_hold(ev: u64) -> Result<(), String> {
    let mut done = Vec::new();
    for allowed in [true, false] {
        let (mut rig, mut store, _control) = committed(701, ev);
        if allowed {
            store.allow_cache_eviction(true);
        }
        super::cuts::group(&mut store, 10, 8, 80);
        store.uploader_check_pending(true);
        let share = image(&store) + COUNTED / 2;
        set_share(&mut store, share);
        store.clock_mut().expect("a cache volume").stop_unarmed();
        let first = 6 * CHUNK + 64;
        store
            .submit(Request {
                id: RequestId(1),
                op: write_op(first, 128, 0x66),
            })
            .expect("submitted");
        if !allowed {
            for _ in 0..3 {
                store.space_timer();
                store.wait(&mut done, Duration::from_millis(5));
            }
            let f = store.space_figures();
            if (f.hold, f.writes_held) != (Some(Hold::Bound), 1) || !done.is_empty() {
                return Err(format!("not allowed: {f:?}, {done:?}"));
            }
            store.allow_cache_eviction(true);
        }
        if !answered(&mut store, &mut done, 1) {
            return Err(format!(
                "allowed {allowed}: the held write not answered: {:?}, {:?}",
                store.space_figures(),
                store.evict_figures()
            ));
        }
        done.clear();
        for block in first..first + 128 {
            rig.model.insert(block, 0x66);
        }
        let f = store.space_figures();
        if f.writes_held_max != 1 || store.evict_figures().evicted != 2 {
            return Err(format!(
                "allowed {allowed}: {f:?} {:?}",
                store.evict_figures()
            ));
        }
        rig.check(&mut store, "the bound's hold")?;
    }
    Ok(())
}

#[test]
fn a_write_held_by_the_bound_wakes_a_pass_and_goes_on_at_its_punch() {
    bound_hold(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_bound_test_notices_a_held_write_that_wakes_no_pass() {
    assert!(bound_hold(EvictMutants::HELD_WRITE_NO_WAKE).is_err());
}

#[test]
fn the_bound_test_notices_a_write_past_the_bound_with_a_check_to_come() {
    assert!(bound_hold(EvictMutants::CUT_HELD_PAST_BOUND).is_err());
}

/// The bound's hold with a cut held and the driver's word on its check
/// (point 4, check 4.3, and point 6; the lead's ruling on #257's
/// re-review, B1): eviction not allowed and cut 2 held throughout, as
/// on a `cache` volume whose head does not descend from its base. From
/// the start until the driver says a check is to come, a write that the
/// bound would hold goes past the bound. Once it says so, the next is
/// held by the bound, through the timer's turns. When the driver rests
/// for good (its check found head not descending from the base,
/// `Step::NoDescent`), it says no check is to come: the held write goes
/// on past the bound at once, with no timer turn, and cut 2 stays held.
fn bound_with_no_check_pending(ev: u64) -> Result<(), String> {
    let (mut rig, mut store, _control) = committed(731, ev);
    super::cuts::group(&mut store, 10, 8, 80);
    if store.held_cuts().is_empty() || store.cache_check_pending() != Some(false) {
        return Err(format!(
            "at the start: {:?}, {:?}",
            store.held_cuts(),
            store.cache_check_pending()
        ));
    }
    let share = image(&store) + COUNTED / 2;
    set_share(&mut store, share);
    store.clock_mut().expect("a cache volume").stop_unarmed();
    if !write_answered(&mut rig, &mut store, 1, (6 * CHUNK + 64, 128), 0x66)? {
        return Err(format!(
            "held before the driver said a check is to come: {:?}",
            store.space_figures()
        ));
    }
    if store.evict_figures().past_bound != 1 {
        return Err(format!("not past the bound: {:?}", store.evict_figures()));
    }
    // The share again just above the image, which write 1 grew.
    let share = image(&store) + COUNTED / 2;
    set_share(&mut store, share);
    store.uploader_check_pending(true);
    let first = 5 * CHUNK + 64;
    let mut done = Vec::new();
    store
        .submit(Request {
            id: RequestId(2),
            op: write_op(first, 128, 0x55),
        })
        .expect("submitted");
    for _ in 0..3 {
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
    }
    let f = store.space_figures();
    if (f.hold, f.writes_held) != (Some(Hold::Bound), 1) || !done.is_empty() {
        return Err(format!("not held with a check to come: {f:?}, {done:?}"));
    }
    // The driver's check: head does not descend from the base.
    store.allow_cache_eviction(false);
    store.uploader_check_pending(false);
    if !answered(&mut store, &mut done, 2) || done.iter().any(|c| c.result.is_err()) {
        return Err(format!(
            "no check to come let the held write not go: {:?}, {done:?}",
            store.space_figures()
        ));
    }
    for block in first..first + 128 {
        rig.model.insert(block, 0x55);
    }
    let e = store.evict_figures();
    if e.past_bound != 2 || e.evicted != 0 || store.held_cuts().is_empty() {
        return Err(format!("{e:?}, {:?}", store.held_cuts()));
    }
    rig.check(&mut store, "no check pending")
}

#[test]
fn with_a_cut_held_and_no_check_to_come_a_write_goes_past_the_bound() {
    bound_with_no_check_pending(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_no_check_pending_test_notices_each_defect_of_the_rule() {
    for ev in [
        EvictMutants::UNPENDING_HELD,
        EvictMutants::CUT_HELD_PAST_BOUND,
        EvictMutants::UNPENDING_NO_RERUN,
    ] {
        assert!(
            bound_with_no_check_pending(ev).is_err(),
            "mutant {ev:#x} not noticed"
        );
    }
}

/// The bound's hold with no check to come (point 4, check 4.3, and
/// point 6; the lead's ruling on #257's review): eviction not allowed
/// and no cut held, as at a start with none, or after the uploader let
/// go a cut whose commit does not descend from the base. Nothing can
/// free space and no check of the uploader will come, so a write that
/// the bound would hold goes on past the bound as the fallback's, with
/// no timer turn: the fallback entered once and said, the overshoot
/// shown, no write held by the bound. Under the reserve the next goes
/// on into it, as the fallback's (Q2; the lead's ruling on #257's
/// re-review, B2): its group can finish. ENOSPC's hold still stops
/// such a write.
fn bound_with_no_cut(ev: u64) -> Result<(), String> {
    let (mut rig, mut store, _control) = committed(711, ev);
    if !store.held_cuts().is_empty() {
        return Err("a cut held".into());
    }
    let share = image(&store) + COUNTED / 2;
    set_share(&mut store, share);
    store.clock_mut().expect("a cache volume").stop_unarmed();
    if !write_answered(&mut rig, &mut store, 1, (6 * CHUNK + 64, 128), 0x66)? {
        return Err(format!(
            "held with no check to come: {:?}, {:?}",
            store.space_figures(),
            store.evict_figures()
        ));
    }
    let said = store.take_hold_said().ok_or("no line past the bound")?;
    if !said.contains("past the bound") || !said.contains("no cut is held") {
        return Err(format!("the line: {said}"));
    }
    let figures = store.cache_figures().expect("a cache volume");
    let f = store.space_figures();
    if store.evict_figures().past_bound != 1
        || figures.past_bound != 1
        || figures.overshoot == 0
        || f.writes_held_max != 0
        || store.evict_figures().evicted != 0
    {
        return Err(format!(
            "past the bound: {figures:?}, {f:?}, {:?}",
            store.evict_figures()
        ));
    }
    // Under the reserve it goes on into it: its group can finish.
    store.set_dirty_data_max(Some(1 << 20));
    rig.disk.set_free(Some(0));
    store.space_timer();
    if !write_answered(&mut rig, &mut store, 2, (5 * CHUNK + 64, 128), 0x55)? {
        return Err(format!(
            "held under the reserve: {:?}",
            store.space_figures()
        ));
    }
    let f = store.space_figures();
    if f.writes_held_max != 0 || store.evict_figures().past_bound != 1 {
        return Err(format!(
            "into the reserve: {f:?}, {:?}",
            store.evict_figures()
        ));
    }
    rig.check(&mut store, "no check to come")?;
    // ENOSPC's hold still stops it: block 1848 of chunk 7 was never
    // written nor punched, and its write allocates on the full file
    // system.
    rig.disk.fill_up(HOME_NAME);
    let mut done = Vec::new();
    store
        .submit(Request {
            id: RequestId(3),
            op: write_op(VOLUME_BLOCKS - 200, 1, 0x77),
        })
        .expect("submitted");
    store.wait(&mut done, Duration::from_millis(5));
    if store.space_figures().hold != Some(Hold::Enospc) || !done.is_empty() {
        return Err(format!("the stop: {:?}, {done:?}", store.space_figures()));
    }
    Ok(())
}

#[test]
fn with_eviction_not_allowed_and_no_cut_held_a_write_goes_past_the_bound() {
    bound_with_no_cut(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_no_cut_test_notices_each_defect_of_the_rule() {
    for ev in [
        EvictMutants::UNCUT_HELD,
        EvictMutants::NO_CHECK_OUT_OF_RESERVE,
    ] {
        assert!(bound_with_no_cut(ev).is_err(), "mutant {ev:#x} not noticed");
    }
}

/// A release that leaves no cut held, with eviction not allowed (point
/// 6; the lead's ruling on #257's review): as the uploader does where a
/// `cache` cut's commit does not descend from the base, eviction stops
/// and cut 2 is let go with the base as it was. The write the bound
/// held while cut 2 was held for upload is tried again at the release,
/// with no timer turn, and goes on past the bound: no check will come.
fn release_leaves_no_cut(ev: u64) -> Result<(), String> {
    let (mut rig, mut store, _control) = committed(721, ev);
    super::cuts::group(&mut store, 10, 8, 80);
    store.uploader_check_pending(true);
    let number = store.held_cuts().first().ok_or("no cut held")?.number;
    let share = image(&store) + COUNTED / 2;
    set_share(&mut store, share);
    store.clock_mut().expect("a cache volume").stop_unarmed();
    let first = 6 * CHUNK + 64;
    let mut done = Vec::new();
    store
        .submit(Request {
            id: RequestId(1),
            op: write_op(first, 128, 0x66),
        })
        .expect("submitted");
    for _ in 0..3 {
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
    }
    let f = store.space_figures();
    if (f.hold, f.writes_held) != (Some(Hold::Bound), 1) || !done.is_empty() {
        return Err(format!("not held by the bound: {f:?}, {done:?}"));
    }
    store.allow_cache_eviction(false);
    if !store.release_cut(number) || !store.held_cuts().is_empty() {
        return Err(format!("cut {number} not let go"));
    }
    if !answered(&mut store, &mut done, 1) || done.iter().any(|c| c.result.is_err()) {
        return Err(format!(
            "the release let the held write not go: {:?}, {:?}, {done:?}",
            store.space_figures(),
            store.evict_figures()
        ));
    }
    for block in first..first + 128 {
        rig.model.insert(block, 0x66);
    }
    let e = store.evict_figures();
    if e.past_bound != 1 || e.evicted != 0 {
        return Err(format!("{e:?}"));
    }
    rig.check(&mut store, "a release that leaves no cut")
}

#[test]
fn a_release_that_leaves_no_cut_lets_a_write_held_by_the_bound_go() {
    release_leaves_no_cut(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_no_cut_release_test_notices_a_release_that_runs_no_held_write() {
    assert!(release_leaves_no_cut(EvictMutants::RELEASE_UNALLOWED_NO_RERUN).is_err());
}

/// The uplink gone (point 8): with the share at one chunk, a pass
/// evicts every candidate, and writes after it go past the bound as the
/// fallback's (their regions since the cut are above the share): the
/// fallback entered once (`cache_past_bound` 1, its line once), an
/// overshoot, and nothing since the cut evicted by the passes after,
/// with cut 2 held and never committed. Fills go past the bound too.
/// The stop is ENOSPC's hold, not the bound's.
fn uplink_gone(ev: u64) -> Result<(), String> {
    let (mut rig, mut store, _control) = committed(801, ev);
    store.allow_cache_eviction(true);
    set_share(&mut store, COUNTED);
    store.allow_cache_eviction(true);
    if store.evict_figures().evicted != 6 || !present_of(&store, WRITTEN).is_empty() {
        return Err(format!("the first pass: {:?}", store.evict_figures()));
    }
    rig.write(&mut store, 1, 3 * CHUNK + 64, 128, 0x33);
    let said = store.take_hold_said().ok_or("no line at the fallback")?;
    if !said.contains("past the bound") {
        return Err(format!("the line: {said}"));
    }
    rig.write(&mut store, 2, 4 * CHUNK + 64, 128, 0x44);
    super::cuts::group(&mut store, 10, 8, 80);
    rig.write(&mut store, 20, 5 * CHUNK + 64, 128, 0x55);
    assert!(run(&mut store, 21, Op::Flush).result.is_ok());
    let figures = store.cache_figures().expect("a cache volume");
    if store.evict_figures().past_bound != 1
        || store.take_hold_said().is_some()
        || figures.past_bound != 1
        || figures.overshoot == 0
    {
        return Err(format!("{figures:?}, {:?}", store.evict_figures()));
    }
    store.allow_cache_eviction(true);
    if present_of(&store, WRITTEN) != [3, 4, 5] {
        return Err(format!(
            "since the cut: present {:?}",
            present_of(&store, WRITTEN)
        ));
    }
    // The check's reads fill chunks 1, 2 and 6 again, over the bound:
    // a fill passes through (point 9).
    let before = store.cache_figures().expect("a cache volume").overshoot;
    rig.check(&mut store, "the uplink gone")?;
    let after = store.cache_figures().expect("a cache volume").overshoot;
    if present_of(&store, WRITTEN) != [1, 2, 3, 4, 5, 6] || after <= before {
        return Err(format!("the fills: overshoot {before} then {after}"));
    }
    // Block 1848 of chunk 7 was never written nor punched: its write
    // allocates on the full file system.
    rig.disk.fill_up(HOME_NAME);
    let mut done = Vec::new();
    store
        .submit(Request {
            id: RequestId(30),
            op: write_op(VOLUME_BLOCKS - 200, 1, 0x66),
        })
        .expect("submitted");
    store.wait(&mut done, Duration::from_millis(5));
    if store.space_figures().hold != Some(Hold::Enospc) || !done.is_empty() {
        return Err(format!("the stop: {:?}, {done:?}", store.space_figures()));
    }
    Ok(())
}

#[test]
fn with_the_uplink_gone_writes_go_past_the_bound_and_nothing_since_the_cut_is_evicted() {
    uplink_gone(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_uplink_test_notices_a_held_cut_evicted() {
    assert!(uplink_gone(EvictMutants::HELD_CUTS_EVICTED).is_err());
}

/// A write held for free space starts no pass (point 3): the image
/// between 90 % and 95 % of its share, a write within the bound is held
/// under the reserve, and the timer's turns evict nothing.
fn free_space_hold(ev: u64) -> Result<(), String> {
    let (rig, mut store, _control) = committed(901, ev);
    store.allow_cache_eviction(true);
    let share = image(&store) * 1000 / 925;
    set_share(&mut store, share);
    store.set_dirty_data_max(Some(1 << 20));
    rig.disk.set_free(Some(0));
    store.space_timer();
    let mut done = Vec::new();
    store
        .submit(Request {
            id: RequestId(1),
            op: write_op(6 * CHUNK + 64, 1, 0x66),
        })
        .expect("submitted");
    for _ in 0..5 {
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
    }
    let f = store.space_figures();
    if (f.hold, f.writes_held) != (Some(Hold::FreeSpace), 1) {
        return Err(format!("not held for free space: {f:?}"));
    }
    if store.evict_figures().evicted != 0 {
        return Err(format!("a pass: {:?}", store.evict_figures()));
    }
    Ok(())
}

#[test]
fn a_write_held_for_free_space_wakes_no_pass() {
    free_space_hold(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_free_space_test_notices_a_pass_it_wakes() {
    assert!(free_space_hold(EvictMutants::FREE_SPACE_WAKES).is_err());
}

/// Commit held cut `number` of group `group` as `commit`: the pending
/// cut, the advance, the release.
fn commit_as(store: &mut InPlace<SimDisk>, number: u64, group: u64, commit: [u8; 32]) {
    let pending = PendingCut {
        cut: CommittedCut {
            state: [0x5b; 16],
            number,
            group,
        },
        token: Some(*b"the next cut tok"),
    };
    for change in [BaseChange::Pending(pending), BaseChange::Advance(commit)] {
        store.change_cache_base(change).expect("asked");
        store
            .cache_base_changed(true)
            .expect("under way")
            .expect("changed");
    }
    assert!(store.release_cut(number));
}

/// A fetch under way covers its chunk (#248's review, blocker 1): the
/// channel's read of block X of chunk 5, never written, begins a fetch
/// that object storage holds back; X is written, cut 2 taken, committed
/// and released, its marks firm; a pass with the share at 0 must not
/// evict chunk 5, for the fetch, once it ends, fills what was absent
/// with the base it was begun on, which no longer holds X. X reads as
/// written (R9).
fn fetch_under_way(ev: u64) -> Result<(), String> {
    const NEWER: [u8; 32] = [0xc2; 32];
    let (mut rig, mut store, control) = committed(1001, ev);
    let x = 5 * CHUNK + 100;
    control.hold(true);
    let mut buf = Buf::zeroed(1);
    if store.read_volume(x, &mut buf).ok() != Some(false) {
        return Err("the channel's read of X did not wait".into());
    }
    rig.write(&mut store, 1, x, 1, 0xAB);
    super::cuts::group(&mut store, 10, 8, 80);
    commit_as(&mut store, 2, 8, NEWER);
    assert!(run(&mut store, 20, Op::Flush).result.is_ok());
    set_share(&mut store, 0);
    store.allow_cache_eviction(true);
    // The fetch ends with the base it was begun on: object storage
    // holds the new commit only after it.
    control.hold(false);
    for _ in 0..5 {
        store.wait(&mut Vec::new(), Duration::from_millis(5));
    }
    rig.remote.commit(&rig.model);
    rig.check(&mut store, "a fetch under way")
}

#[test]
fn a_chunk_under_a_fetch_under_way_is_not_evicted() {
    fetch_under_way(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_fetch_test_notices_a_chunk_evicted_under_a_fetch() {
    assert!(fetch_under_way(EvictMutants::FETCH_EVICTED).is_err());
}

/// Tentative marks (#248's review, blocker 2). Chunks 1 to 6 are
/// evicted, then filled again, no flush since: every mark of them is
/// tentative. With no sync of the image under way, a write held by the
/// bound goes on: a pass evicts a tentative chunk (ZFS sends no flush
/// while its write is held). With a flush's sync of the image under way,
/// a pass evicts no tentative chunk: the sync took their bits as they
/// were when it began, and would make firm at its end a bit set again
/// after the eviction, which it did not cover.
fn tentative(ev: u64) -> Result<(), String> {
    let mut done = Vec::new();
    for syncing in [false, true] {
        let (rig, mut store, _control) = committed(1101, ev);
        set_share(&mut store, 0);
        store.allow_cache_eviction(true);
        if !present_of(&store, WRITTEN).is_empty() {
            return Err(format!(
                "evicted: present {:?}",
                present_of(&store, WRITTEN)
            ));
        }
        set_share(&mut store, 1 << 40);
        rig.check(&mut store, "filled again")?;
        if present_of(&store, WRITTEN) != [1, 2, 3, 4, 5, 6] {
            return Err(format!("filled: present {:?}", present_of(&store, WRITTEN)));
        }
        if syncing {
            rig.disk.hold_syncs_of(HOME_NAME);
            store
                .submit(Request {
                    id: RequestId(1),
                    op: Op::Flush,
                })
                .expect("submitted");
            set_share(&mut store, 0);
            store.allow_cache_eviction(true);
            if present_of(&store, WRITTEN) != [1, 2, 3, 4, 5, 6] {
                return Err(format!(
                    "a sync under way: present {:?}",
                    present_of(&store, WRITTEN)
                ));
            }
            rig.disk.release_syncs();
            if !answered(&mut store, &mut done, 1) {
                return Err("the flush not answered".into());
            }
        } else {
            let share = image(&store) + COUNTED / 2;
            set_share(&mut store, share);
            store.clock_mut().expect("a cache volume").stop_unarmed();
            let first = 7 * CHUNK;
            store
                .submit(Request {
                    id: RequestId(1),
                    op: write_op(first, 64, 0x77),
                })
                .expect("submitted");
            if !answered(&mut store, &mut done, 1) {
                return Err(format!(
                    "the held write not answered: {:?}, {:?}",
                    store.space_figures(),
                    store.evict_figures()
                ));
            }
            if store.evict_figures().evicted <= 6 {
                return Err(format!("no tentative chunk: {:?}", store.evict_figures()));
            }
        }
        done.clear();
        rig.check(&mut store, "tentative marks")?;
    }
    Ok(())
}

#[test]
fn a_tentative_chunk_is_evicted_unless_a_sync_of_the_image_is_under_way() {
    tentative(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_tentative_test_notices_each_defect_of_the_rule() {
    for ev in [
        EvictMutants::TENTATIVE_REFUSED,
        EvictMutants::TENTATIVE_EVICTED,
    ] {
        assert!(tentative(ev).is_err(), "mutant {ev:#x} not noticed");
    }
}

/// A chunk is counted once in a step (#248's review, blocker 3): the
/// bits of chunks 3 to 6 set, those of 1 and 2 clear, a pass that needs
/// three chunks evicts 1 and 2, clears the others' bits, and in the
/// same step turns again: chunks 1 and 2, batched and not punched yet,
/// are not counted again, and chunk 3 is evicted, down to 90 %.
fn counted_once(ev: u64) -> Result<(), String> {
    let (rig, mut store, _control) = committed(1201, ev);
    store
        .clock_mut()
        .expect("a cache volume")
        .clear_referenced();
    for chunk in 3..=6 {
        assert!(run(&mut store, chunk, read_op(chunk * CHUNK, 1))
            .result
            .is_ok());
    }
    let share = share_for(&store, 3);
    set_share(&mut store, share);
    store.allow_cache_eviction(true);
    let f = store.evict_figures();
    if f.evicted != 3
        || present_of(&store, WRITTEN) != [4, 5, 6]
        || image(&store) > share / 100 * 90
    {
        return Err(format!(
            "{f:?}, present {:?}, image {} of {share}",
            present_of(&store, WRITTEN),
            image(&store)
        ));
    }
    rig.check(&mut store, "counted once")
}

#[test]
fn a_chunk_batched_in_a_step_is_counted_once() {
    counted_once(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_count_test_notices_a_chunk_counted_twice() {
    assert!(counted_once(EvictMutants::COUNTED_TWICE).is_err());
}

/// A step visits a bounded number of slots ([`super::evict::EVICT_VISITS`],
/// here three): with eviction not allowed, a pass that the share at 0
/// starts finds no candidate, and its turn of the table's slots is
/// walked over several steps; the pass stays on until the whole turn
/// is walked, then stops, once.
fn visits_bounded(ev: u64) -> Result<(), String> {
    let (_rig, mut store, _control) = committed(1301, ev);
    store
        .clock_mut()
        .expect("a cache volume")
        .set_visit_limit(3);
    set_share(&mut store, 0);
    store.poll(&mut Vec::new());
    let f = store.evict_figures();
    if (f.on, f.passes, f.evicted) != (true, 2, 0) {
        return Err(format!("the first step: {f:?}"));
    }
    for _ in 0..10 {
        store.poll(&mut Vec::new());
    }
    let f = store.evict_figures();
    if (f.on, f.passes, f.evicted) != (false, 2, 0) {
        return Err(format!("the turn: {f:?}"));
    }
    Ok(())
}

#[test]
fn a_step_visits_a_bounded_number_of_slots() {
    visits_bounded(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_visit_test_notices_an_unbounded_step() {
    assert!(visits_bounded(EvictMutants::VISITS_UNBOUNDED).is_err());
}

/// Step `store`'s pass until it is off, by polls: the steps taken,
/// `None` if it was still on after many.
fn until_off(store: &mut InPlace<SimDisk>) -> Option<u64> {
    let mut steps = 0;
    while store.evict_figures().on {
        if steps > 100 {
            return None;
        }
        store.poll(&mut Vec::new());
        steps += 1;
    }
    Some(steps)
}

/// The status's running totals (M3.8, step 4c): `cache_evicted`, the
/// chunks evicted since the start, and `cache_passes`, the passes run,
/// as the store gives them to the status ([`InPlace::cache_figures`]).
/// Three slots a step and every bit clear: a pass that must evict four
/// chunks takes several steps, a batch each; a second pass evicts one
/// more. The totals grow by the chunks gone, five, and by the passes,
/// two, however many steps and batches they took.
fn running_totals(ev: u64) -> Result<(), String> {
    let (rig, mut store, _control) = committed(1601, ev);
    // The share far off: the pass this wakes stops at once.
    store.allow_cache_eviction(true);
    let clock = store.clock_mut().expect("a cache volume");
    clock.set_visit_limit(3);
    clock.clear_referenced();
    let before = store.cache_figures().expect("a cache volume");
    let mut steps = 0;
    for k in [4, 1] {
        let share = share_for(&store, k);
        set_share(&mut store, share);
        // The pass is woken, and takes its first step.
        store.allow_cache_eviction(true);
        steps += 1 + until_off(&mut store).ok_or("a pass that never ends")?;
    }
    let f = store.cache_figures().expect("a cache volume");
    let gone = (WRITTEN.count() - present_of(&store, WRITTEN).len()) as u64;
    let totals = (f.evicted - before.evicted, f.passes - before.passes);
    if gone != 5 || totals != (gone, 2) || steps < 3 {
        return Err(format!(
            "evicted and passes {totals:?}, {gone} chunks gone in {steps} steps: {f:?}"
        ));
    }
    rig.check(&mut store, "the running totals")
}

#[test]
fn the_status_counts_the_chunks_evicted_and_the_passes_since_the_start() {
    running_totals(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_totals_test_notices_a_batch_not_counted_and_a_pass_counted_per_step() {
    for ev in [
        EvictMutants::EVICTED_NOT_COUNTED,
        EvictMutants::PASSES_PER_STEP,
    ] {
        assert!(running_totals(ev).is_err(), "mutant {ev:#x} not noticed");
    }
}

/// A request busy on the threads covers its chunk (#248's review): on
/// the I/O with threads, a read of chunk 2 served from the image, or a
/// write into it, is held busy on a thread (the disk holds its direct
/// I/O); with the share at 0, the pass evicts every other candidate and
/// not chunk 2, and evicts it once the request has ended. A write names
/// its region too, which keeps the chunk on its own: its part sets that
/// rule aside ([`EvictMutants::NAMED_EVICTED`]), so that only the
/// request keeps the chunk, and object storage is given what it wrote,
/// as an upload would. Every block still reads as written.
fn busy_on_threads(ev: u64, io: IoMode, writing: bool) -> Result<(), String> {
    let what = format!("{io:?}, writing {writing}");
    let ev = if writing {
        ev | EvictMutants::NAMED_EVICTED
    } else {
        ev
    };
    let (mut rig, mut store, _control) = committed_io(1401, ev, io);
    let first = 2 * CHUNK;
    if writing {
        // Its region named and durable: the held write goes on at once,
        // to a thread.
        rig.write(&mut store, 1, first, 1, 0x21);
    }
    set_share(&mut store, 0);
    rig.disk.hold_direct_io(1);
    let _release = Releases(&rig.disk);
    let op = if writing {
        write_op(first, 1, 0x22)
    } else {
        read_op(first, 1)
    };
    store
        .submit(Request {
            id: RequestId(2),
            op,
        })
        .expect("submitted");
    super::until_held(&rig.disk);
    store.allow_cache_eviction(true);
    if present_of(&store, WRITTEN) != [2] {
        return Err(format!(
            "{what}: busy: present {:?}",
            present_of(&store, WRITTEN)
        ));
    }
    rig.disk.release_direct_io();
    let mut done = Vec::new();
    if !until_done(&mut store, &mut done, 2) {
        return Err(format!("{what}: the request never ended"));
    }
    if let Some(c) = done.iter().find(|c| c.result.is_err()) {
        return Err(format!("{what}: {c:?}"));
    }
    if writing {
        rig.model.insert(first, 0x22);
        rig.remote.commit(&rig.model);
    }
    store.allow_cache_eviction(true);
    if !present_of(&store, WRITTEN).is_empty() {
        return Err(format!(
            "{what}: ended: present {:?}",
            present_of(&store, WRITTEN)
        ));
    }
    rig.check(&mut store, &what)
}

#[test]
fn a_chunk_under_a_request_busy_on_a_thread_is_evicted_only_once_it_ends() {
    for io in [IoMode::default(), OTHER_IO[0]] {
        for writing in [false, true] {
            busy_on_threads(0, io, writing).unwrap_or_else(|e| panic!("{e}"));
        }
    }
}

#[test]
fn the_busy_test_notices_a_busy_request_left_out() {
    for writing in [false, true] {
        assert!(
            busy_on_threads(EvictMutants::BUSY_LEFT_OUT, OTHER_IO[0], writing).is_err(),
            "writing {writing}"
        );
    }
}

/// Whether a turn found a candidate is kept from one step to the next
/// (#248's review): three slots a step, the only candidates in the three
/// slots from the hand, their bits set; the other chunks written are
/// named by a write since the cut. The first turn, walked over several
/// steps, only clears the candidates' bits, in its first step; it found
/// candidates, so the pass goes on, evicts them in its second turn, and
/// stops after a turn with none.
fn turn_over_steps(ev: u64) -> Result<(), String> {
    let (mut rig, mut store, _control) = committed(1501, ev);
    // The share far off: the pass this wakes stops at once.
    store.allow_cache_eviction(true);
    let clock = store.clock_mut().expect("a cache volume");
    clock.set_visit_limit(3);
    let hand = clock.hand();
    let map = &store.cache.as_ref().expect("a cache volume").map;
    let slots = map.slots_len();
    let first_step: Vec<usize> = (0..3).map(|i| (hand + i) % slots).collect();
    let (candidates, others): (Vec<u64>, Vec<u64>) = WRITTEN.partition(|&chunk| {
        map.slot_of(chunk)
            .is_some_and(|slot| first_step.contains(&slot))
    });
    if candidates.is_empty() || slots <= 3 {
        return Err(format!(
            "slots {slots}, the hand at {hand}, candidates {candidates:?}"
        ));
    }
    for (id, &chunk) in (10..).zip(&others) {
        rig.write(&mut store, id, chunk * CHUNK + 200, 1, 0x70 + chunk as u8);
    }
    for &chunk in &candidates {
        assert!(run(&mut store, 20 + chunk, read_op(chunk * CHUNK, 1))
            .result
            .is_ok());
        if !store.referenced(chunk) {
            return Err(format!("chunk {chunk}'s bit is clear"));
        }
    }
    set_share(&mut store, 0);
    store.poll(&mut Vec::new());
    let f = store.evict_figures();
    if f.evicted != 0 || !f.on {
        return Err(format!("the first step: {f:?}"));
    }
    for _ in 0..20 {
        store.poll(&mut Vec::new());
    }
    let f = store.evict_figures();
    if f.evicted != candidates.len() as u64 || f.on || present_of(&store, WRITTEN) != others {
        return Err(format!(
            "the pass: {f:?}, present {:?}, candidates {candidates:?}",
            present_of(&store, WRITTEN)
        ));
    }
    rig.check(&mut store, "a turn over steps")
}

#[test]
fn a_turn_walked_over_several_steps_keeps_what_it_found() {
    turn_over_steps(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_turn_test_notices_what_a_turn_found_forgotten_at_each_step() {
    assert!(turn_over_steps(EvictMutants::FOUND_RESET_EACH_STEP).is_err());
}

/// Plant each of `plants` (`serve --plant` given more than once): an
/// error where one is not planted.
fn plant_all(store: &mut InPlace<SimDisk>, plants: &[Plant]) -> Result<(), String> {
    for &plant in plants {
        if !store.plant(plant) {
            return Err(format!("{plant:?} not planted"));
        }
    }
    Ok(())
}

/// `serve --plant punch-first` (step 4c): an eviction killed at its
/// first punch (`--kill-at-evict punch:1`, the kill a halt of the disk,
/// then a death) and started again in the same boot. With the plant
/// off, the map's pages and sync come before the punch, and every block
/// reads back. With it on, the punch comes before the map's pages are
/// written: the chunk is still present in the map and punched in the
/// image, and a start in the same boot, with no power cut, reads a block
/// of it as zeros. `with`: planted too, before (`serve --plant` given
/// more than once).
fn killed_at_first_punch(plant: bool, with: &[Plant]) -> Result<(), String> {
    let (rig, mut store, _control) = committed(1401, 0);
    plant_all(&mut store, with)?;
    if plant && !store.plant(Plant::PunchFirst) {
        return Err("not planted".into());
    }
    let fired: Arc<Mutex<Option<(String, Counts)>>> = Arc::default();
    store.kill_at_evict(
        EvictPoint::Punch,
        1,
        Box::new({
            let (disk, fired) = (rig.disk.clone(), fired.clone());
            move |said: &str| {
                *fired.lock().expect("the record") = Some((said.to_owned(), counts(&disk)));
                disk.halt_after(0);
            }
        }),
    );
    let before = counts(&rig.disk);
    let share = share_for(&store, 2);
    set_share(&mut store, share);
    store.allow_cache_eviction(true);
    let Some((said, at)) = fired.lock().expect("the record").clone() else {
        return Err("the kill point was not reached".into());
    };
    // What the disk had had at the first punch: the map's pages and its
    // sync, unless the plant punched first.
    let want = (!plant, u64::from(!plant), CHUNK * BLOCK);
    let got = (
        at.map_writes > before.map_writes,
        at.map_syncs - before.map_syncs,
        at.punched - before.punched,
    );
    if got != want {
        return Err(format!("at the punch {got:?}, not {want:?}: {said}"));
    }
    drop(store);
    rig.disk.kill();
    rig.disk.clear_faults();
    let (mut store, _control) = rig.start(BOOT)?;
    rig.check(&mut store, "the same boot")
}

#[test]
fn the_plant_punch_first_loses_a_block_at_a_kill_after_its_first_punch() {
    killed_at_first_punch(false, &[]).unwrap_or_else(|e| panic!("off: {e}"));
    let lost = killed_at_first_punch(true, &[]).expect_err("the plant changes nothing");
    assert!(lost.contains("is not what it held"), "{lost}");
    // N1's own test notices it too.
    let (_rig, mut store, _control) = committed(1402, 0);
    assert!(store.plant(Plant::PunchFirst));
    assert_eq!(store.planted(), [Plant::PunchFirst]);
    let clock = store.clock_mut().expect("a cache volume");
    assert!(clock.mutants.has(EvictMutants::PUNCH_BEFORE_PAGES));
    assert!(evict_cut_short(EvictMutants::PUNCH_BEFORE_PAGES).is_err());
}

/// `serve --plant no-evict` (step 4c): with eviction allowed and the
/// share two chunks under the image, a pass evicts two chunks; with
/// the plant none starts, whatever wakes it (an `allow_cache_eviction`,
/// the timer), and every chunk stays. The passes counted are those
/// after the plant. `with`: planted too, before.
fn no_evict(plant: bool, with: &[Plant]) -> Result<(u64, u64, Vec<u64>), String> {
    let (rig, mut store, _control) = committed(1411, 0);
    plant_all(&mut store, with)?;
    if plant && !store.plant(Plant::NoEvict) {
        return Err("not planted".into());
    }
    // The release's pass, before the plant.
    let passes = store.evict_figures().passes;
    let share = share_for(&store, 2);
    set_share(&mut store, share);
    store.allow_cache_eviction(true);
    for _ in 0..3 {
        store.space_timer();
        store.wait(&mut Vec::new(), Duration::from_millis(5));
    }
    let f = store.evict_figures();
    let present = present_of(&store, WRITTEN);
    rig.check(&mut store, "no-evict")?;
    Ok((f.evicted, f.passes - passes, present))
}

#[test]
fn the_plant_no_evict_starts_no_pass() {
    let (evicted, passes, present) = no_evict(false, &[]).unwrap_or_else(|e| panic!("off: {e}"));
    assert_eq!((evicted, present), (2, vec![3, 4, 5, 6]));
    assert!(passes >= 1);
    let on = no_evict(true, &[]).unwrap_or_else(|e| panic!("on: {e}"));
    assert_eq!(on, (0, 0, WRITTEN.collect::<Vec<_>>()));
}

/// Whether a wake is still pending (`InPlace::evicting`, which makes
/// `serve` turn the queue's thread again at once) after an
/// `allow_cache_eviction(true)` and a poll, where no pass can run: the
/// no-evict plant on a bounded volume (`plant`), or no bound
/// (`!plant`). The wake must be consumed even so, or `serve` spins.
fn wake_left_pending(plant: bool) -> Result<bool, String> {
    let (_rig, mut store, _control) = committed(1412, 0);
    if plant {
        if !store.plant(Plant::NoEvict) {
            return Err("not planted".into());
        }
        let share = share_for(&store, 2);
        set_share(&mut store, share);
    } else {
        store.cache.as_mut().expect("a cache volume").bound = None;
    }
    store.allow_cache_eviction(true);
    store.poll(&mut Vec::new());
    let pending = store.evicting();
    store.wake_pass();
    store.poll(&mut Vec::new());
    if store.evict_figures().evicted != 0 {
        return Err(format!("a pass evicted: {:?}", store.evict_figures()));
    }
    Ok(pending || store.evicting())
}

#[test]
fn a_wake_with_no_pass_to_run_is_consumed() {
    assert_eq!(wake_left_pending(true), Ok(false), "the no-evict plant");
    assert_eq!(wake_left_pending(false), Ok(false), "no bound");
}

/// `serve --plant no-fallback` (step 4c): the uplink gone, every
/// candidate evicted and the share one chunk, a write of new blocks is
/// of the fallback: it goes past the bound (`cache_past_bound` 1). With
/// the plant it is held by the bound instead, through the timer's turns,
/// and nothing goes past the bound. `with`: planted too, before.
fn no_fallback(plant: bool, with: &[Plant]) -> Result<bool, String> {
    let (_rig, mut store, _control) = committed(1421, 0);
    plant_all(&mut store, with)?;
    if plant && !store.plant(Plant::NoFallback) {
        return Err("not planted".into());
    }
    set_share(&mut store, COUNTED);
    store.allow_cache_eviction(true);
    if store.evict_figures().evicted != 6 {
        return Err(format!("the first pass: {:?}", store.evict_figures()));
    }
    let mut done = Vec::new();
    store
        .submit(Request {
            id: RequestId(1),
            op: write_op(3 * CHUNK + 64, 128, 0x33),
        })
        .expect("submitted");
    for _ in 0..3 {
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
    }
    let gone_on = answered(&mut store, &mut done, 1);
    let (f, past) = (store.space_figures(), store.evict_figures().past_bound);
    let want = if gone_on {
        (None, 0, 1)
    } else {
        (Some(Hold::Bound), 1, 0)
    };
    if (f.hold, f.writes_held, past) != want || done.iter().any(|c| c.result.is_err()) {
        return Err(format!("{f:?}, past the bound {past}, {done:?}"));
    }
    Ok(gone_on)
}

#[test]
fn the_plant_no_fallback_holds_a_write_that_would_go_past_the_bound() {
    assert_eq!(no_fallback(false, &[]), Ok(true));
    assert_eq!(no_fallback(true, &[]), Ok(false));
}

/// The fallback with no pass: eviction not allowed, cut 2 held and the
/// driver having said nothing of a check to come, a write that the bound
/// would hold goes past the bound instead (`BoundCheck::NoCheck`,
/// `cache_past_bound` 1). With `no-fallback` it is held by the bound,
/// through the timer's turns, and nothing goes past the bound. No pass
/// runs here, planted or not, so `no-evict` changes none of it.
/// `plants` planted first. True where the write went on.
fn fallback_with_no_pass(plants: &[Plant]) -> Result<bool, String> {
    let (_rig, mut store, _control) = committed(1451, 0);
    plant_all(&mut store, plants)?;
    super::cuts::group(&mut store, 10, 8, 80);
    let share = image(&store) + COUNTED / 2;
    set_share(&mut store, share);
    store.clock_mut().expect("a cache volume").stop_unarmed();
    let mut done = Vec::new();
    store
        .submit(Request {
            id: RequestId(1),
            op: write_op(6 * CHUNK + 64, 128, 0x66),
        })
        .expect("submitted");
    for _ in 0..3 {
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
    }
    let gone_on = answered(&mut store, &mut done, 1);
    let (f, e) = (store.space_figures(), store.evict_figures());
    let want = if gone_on {
        (None, 0, 1)
    } else {
        (Some(Hold::Bound), 1, 0)
    };
    if (f.hold, f.writes_held, e.past_bound) != want
        || e.evicted != 0
        || done.iter().any(|c| c.result.is_err())
    {
        return Err(format!("{f:?}, {e:?}, {done:?}"));
    }
    Ok(gone_on)
}

/// `serve --plant no-evict --plant no-fallback` (step 4c, the option
/// given more than once): each plant does with the other what it does
/// alone. No pass starts, whatever wakes it, and every chunk stays
/// ([`no_evict`] with `no-fallback` planted too); the write of the
/// fallback with no pass is held by the bound and nothing goes past it
/// ([`fallback_with_no_pass`]), where `no-evict` alone lets it go past.
///
/// Mutant: either plant not planted (the second of a pair dropped).
#[test]
fn the_plants_no_evict_and_no_fallback_compose() {
    use Plant::{NoEvict, NoFallback};
    let on = no_evict(true, &[NoFallback]).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(on, (0, 0, WRITTEN.collect::<Vec<_>>()));
    assert_eq!(fallback_with_no_pass(&[]), Ok(true), "no plant");
    assert_eq!(
        fallback_with_no_pass(&[NoEvict]),
        Ok(true),
        "no-evict alone"
    );
    assert_eq!(
        fallback_with_no_pass(&[NoFallback]),
        Ok(false),
        "no-fallback alone"
    );
    for plants in [[NoEvict, NoFallback], [NoFallback, NoEvict]] {
        assert_eq!(fallback_with_no_pass(&plants), Ok(false), "{plants:?}");
    }
}

/// `serve --plant no-fallback --plant punch-first` (step 4c, the option
/// given more than once): each plant does with the other what it does
/// alone. An eviction killed at its first punch loses a block
/// ([`killed_at_first_punch`] with `no-fallback` planted too), and the
/// write of the fallback is held by the bound, nothing past it
/// ([`no_fallback`] and [`fallback_with_no_pass`] with `punch-first`
/// planted too), where `punch-first` alone lets it go past.
///
/// Mutant: either plant not planted (the second of a pair dropped).
#[test]
fn the_plants_no_fallback_and_punch_first_compose() {
    use Plant::{NoFallback, PunchFirst};
    killed_at_first_punch(false, &[NoFallback]).unwrap_or_else(|e| panic!("off: {e}"));
    let lost = killed_at_first_punch(true, &[NoFallback]).expect_err("punch-first changes nothing");
    assert!(lost.contains("is not what it held"), "{lost}");
    assert_eq!(
        no_fallback(false, &[PunchFirst]),
        Ok(true),
        "punch-first alone"
    );
    assert_eq!(no_fallback(true, &[PunchFirst]), Ok(false));
    assert_eq!(
        fallback_with_no_pass(&[PunchFirst]),
        Ok(true),
        "punch-first alone"
    );
    assert_eq!(fallback_with_no_pass(&[PunchFirst, NoFallback]), Ok(false));
}

/// `serve --plant no-wake` (step 4c): a write held by the bound, with
/// eviction allowed, wakes a pass that evicts two chunks; it goes on at
/// the punch. With the plant the pass still evicts, but the held write
/// is not run again by it, nor by an `allow_cache_eviction(true)`: it
/// waits for the free-space timer's turn, and goes on then, but only
/// at a turn 600 ms or more after the allow (a turn at once leaves it
/// held), so that a rig's check of the allow, looking every 100 to
/// 200 ms, never takes the timer's run for the allow's. Without the
/// plant no allow is recorded and the timer never waits.
fn no_wake(plant: bool) -> Result<bool, String> {
    let (mut rig, mut store, _control) = committed(1431, 0);
    if plant && !store.plant(Plant::NoWake) {
        return Err("not planted".into());
    }
    store.allow_cache_eviction(true);
    if !plant
        && (store.no_wake_allowed_at.is_some() || store.no_wake_waits(std::time::Instant::now()))
    {
        return Err("an allow recorded for the timer without the plant".into());
    }
    let share = image(&store) + COUNTED / 2;
    set_share(&mut store, share);
    store.clock_mut().expect("a cache volume").stop_unarmed();
    let first = 6 * CHUNK + 64;
    let mut done = Vec::new();
    store
        .submit(Request {
            id: RequestId(1),
            op: write_op(first, 128, 0x66),
        })
        .expect("submitted");
    let at_punch = answered(&mut store, &mut done, 1);
    if !at_punch {
        store.allow_cache_eviction(true);
        if answered(&mut store, &mut done, 1) {
            return Err("an allow_cache_eviction ran the held write".into());
        }
        if store.space_figures().hold != Some(Hold::Bound) {
            return Err(format!("not held: {:?}", store.space_figures()));
        }
        // The timer's turn at once after an allow leaves it held; the
        // wait ends 600 ms after the allow.
        store.allow_cache_eviction(true);
        let allowed = store.no_wake_allowed_at.ok_or("the allow not recorded")?;
        let waits =
            [0, 599, 600, 1000].map(|ms| store.no_wake_waits(allowed + Duration::from_millis(ms)));
        if waits != [true, true, false, false] {
            return Err(format!(
                "the timer waits at 0, 599, 600, 1000 ms: {waits:?}"
            ));
        }
        store.space_timer();
        if answered(&mut store, &mut done, 1) {
            return Err("the timer ran the held write at once after the allow".into());
        }
        // `answered` gave up after a second: the wait is over.
        if allowed.elapsed() < Duration::from_millis(600) {
            return Err("less than 600 ms after the allow".into());
        }
        store.space_timer();
        if !answered(&mut store, &mut done, 1) {
            return Err("the timer did not run the held write".into());
        }
    }
    if store.evict_figures().evicted != 2 || done.iter().any(|c| c.result.is_err()) {
        return Err(format!("{:?}, {done:?}", store.evict_figures()));
    }
    for block in first..first + 128 {
        rig.model.insert(block, 0x66);
    }
    rig.check(&mut store, "no-wake")?;
    Ok(at_punch)
}

#[test]
fn the_plant_no_wake_leaves_a_held_write_to_the_timer() {
    assert_eq!(no_wake(false), Ok(true));
    assert_eq!(no_wake(true), Ok(false));
}

/// `serve --plant hold-error` (step 4c), the bound's hold: a write that
/// the bound would hold, eviction not allowed and cut 2 held for the
/// uploader's check, fails with the volume instead of being held.
fn bound_hold_error(plant: bool) -> Result<Option<Result<(), BlkError>>, String> {
    let (_rig, mut store, _control) = committed(1441, 0);
    if plant && !store.plant(Plant::HoldError) {
        return Err("not planted".into());
    }
    super::cuts::group(&mut store, 10, 8, 80);
    store.uploader_check_pending(true);
    let share = image(&store) + COUNTED / 2;
    set_share(&mut store, share);
    let mut done = Vec::new();
    store
        .submit(Request {
            id: RequestId(1),
            op: write_op(6 * CHUNK + 64, 128, 0x66),
        })
        .expect("submitted");
    store.wait(&mut done, Duration::from_millis(5));
    let f = store.space_figures();
    let answer = done.iter().find(|c| c.id.0 == 1).map(|c| c.result);
    let held = (f.hold, f.writes_held) == (Some(Hold::Bound), 1);
    if held == answer.is_some() || store.is_failed() != answer.is_some() {
        return Err(format!("{f:?}, {done:?}, failed {}", store.is_failed()));
    }
    Ok(answer)
}

#[test]
fn the_plant_hold_error_fails_a_write_the_bound_would_hold() {
    assert_eq!(bound_hold_error(false), Ok(None));
    assert_eq!(bound_hold_error(true), Ok(Some(Err(BlkError::Failed))));
}

/// Submit a write of `count` blocks from `first` with `byte`, wait at
/// most a second for its answer, and note it in the rig: false where it
/// is not answered (held), and the rig is left as it was.
fn write_answered(
    rig: &mut Rig,
    store: &mut InPlace<SimDisk>,
    id: u64,
    (first, count): (u64, u64),
    byte: u8,
) -> Result<bool, String> {
    store
        .submit(Request {
            id: RequestId(id),
            op: write_op(first, count, byte),
        })
        .map_err(|e| format!("write {id}: {e:?}"))?;
    let mut done = Vec::new();
    if !answered(store, &mut done, id) {
        return Ok(false);
    }
    for c in done {
        if c.result.is_err() {
            return Err(format!("request {}: {:?}", c.id.0, c.result));
        }
    }
    for block in first..first + count {
        rig.model.insert(block, byte);
    }
    Ok(true)
}

/// The bound's hold let go by a release (point 4, check 4.3, and point
/// 6; step 5). Eviction is allowed, but no chunk is a candidate: chunks
/// 1 to 5 are filled whole by reads and then have a block rewritten
/// (nothing allocated), and chunk 6 has blocks 64 to 95 written, so
/// every chunk present but the labels' has a region named since cut 1;
/// cut 2 is taken. A write of blocks 96 to 127 of chunk 6, in its named
/// region, takes used past the bound with the since-cut regions at the
/// share: it is held by the bound (`cache_hold` 1), and neither the
/// pass it wakes nor the timer's find anything to evict. Cut 2's commit
/// and release clear the names: the release wakes a pass, which
/// evicts, and the write goes on at its punch, with no timer turn after
/// the release. The release does so by two ways, each enough alone: it
/// wakes the pass, whose punch runs the held writes again, and it runs
/// them again itself, where the write, held again, wakes the pass. The
/// defect is a release that does neither (`mutants`, the store's).
fn release_lets_go(ev: u64, mutants: u128) -> Result<(), String> {
    const NEWER: [u8; 32] = [0xc2; 32];
    let (mut rig, mut store, _control) = committed(1601, ev);
    store.mutants = Mutants(mutants);
    store.allow_cache_eviction(true);
    for chunk in 1..=5u64 {
        for part in 0..CHUNK / 64 {
            let first = chunk * CHUNK + part * 64;
            assert!(run(&mut store, 100 + first, read_op(first, 64))
                .result
                .is_ok());
        }
        rig.write(&mut store, chunk, chunk * CHUNK, 1, 0x20 + chunk as u8);
    }
    rig.write(&mut store, 6, 6 * CHUNK + 64, 32, 0x26);
    super::cuts::group(&mut store, 10, 8, 80);
    let region = super::cuts::TEST_INTENT_REGION;
    let since_cut = store.intent_figures().ok_or("no intent map")?.named * region;
    set_share(&mut store, since_cut);
    store.clock_mut().expect("a cache volume").stop_unarmed();
    let mut done = Vec::new();
    let first = 6 * CHUNK + 96;
    store
        .submit(Request {
            id: RequestId(20),
            op: write_op(first, 32, 0x66),
        })
        .expect("submitted");
    for _ in 0..3 {
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
    }
    let f = store.space_figures();
    let e = store.evict_figures();
    if (f.hold, f.writes_held) != (Some(Hold::Bound), 1)
        || !done.is_empty()
        || e.evicted != 0
        || e.passes == 0
    {
        return Err(format!("not held by the bound: {f:?}, {e:?}, {done:?}"));
    }
    rig.remote.commit(&rig.model);
    commit_as(&mut store, 2, 8, NEWER);
    if !answered(&mut store, &mut done, 20) {
        return Err(format!(
            "the release let the held write not go: {:?}, {:?}",
            store.space_figures(),
            store.evict_figures()
        ));
    }
    for block in first..first + 32 {
        rig.model.insert(block, 0x66);
    }
    if store.evict_figures().evicted == 0 {
        return Err(format!("no eviction: {:?}", store.evict_figures()));
    }
    rig.check(&mut store, "a release")
}

#[test]
fn a_release_lets_a_write_held_by_the_bound_go() {
    release_lets_go(0, 0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_release_test_notices_a_release_that_lets_no_held_write_go() {
    // Each way alone is enough.
    assert!(release_lets_go(EvictMutants::RELEASE_NO_WAKE, 0).is_ok());
    assert!(release_lets_go(0, Mutants::RELEASE_NOT_RETRYING).is_ok());
    assert!(release_lets_go(EvictMutants::RELEASE_NO_WAKE, Mutants::RELEASE_NOT_RETRYING).is_err());
}

/// A half-written group whose regions exceed the share completes with
/// no release (point 4, check 4.2, the fallback; step 5): after cut 1's
/// release, writes of blocks 64 to 255 of chunks 1 to 6, the open group
/// (no cut taken, nothing released, no timer turn), name three regions
/// of each chunk, above a share of two chunks' count. With eviction
/// allowed or not, every write is answered and none is held; the
/// fallback is entered once and said; the overshoot is shown. A pass
/// after the group evicts nothing written since the cut: chunks 1 to 6
/// stay present and read as written.
fn half_written(ev: u64) -> Result<(), String> {
    for allowed in [false, true] {
        let (mut rig, mut store, _control) = committed(1701, ev);
        if allowed {
            store.allow_cache_eviction(true);
        }
        set_share(&mut store, 2 * COUNTED);
        for chunk in WRITTEN {
            let span = (chunk * CHUNK + 64, CHUNK - 64);
            if !write_answered(&mut rig, &mut store, chunk, span, 0x30 + chunk as u8)? {
                return Err(format!(
                    "allowed {allowed}: write {chunk} held: {:?}, {:?}",
                    store.space_figures(),
                    store.evict_figures()
                ));
            }
        }
        let said = store.take_hold_said().ok_or("no line at the fallback")?;
        if !said.contains("past the bound") {
            return Err(format!("the line: {said}"));
        }
        if allowed {
            // A pass, woken.
            store.allow_cache_eviction(true);
        }
        let figures = store.cache_figures().expect("a cache volume");
        let f = store.space_figures();
        if store.evict_figures().past_bound != 1
            || figures.past_bound != 1
            || figures.overshoot == 0
            || figures.overshoot_max < figures.overshoot
            || f.writes_held_max != 0
        {
            return Err(format!(
                "allowed {allowed}: {figures:?}, {f:?}, {:?}",
                store.evict_figures()
            ));
        }
        if present_of(&store, WRITTEN) != WRITTEN.collect::<Vec<_>>() {
            return Err(format!(
                "allowed {allowed}: since the cut evicted: present {:?}",
                present_of(&store, WRITTEN)
            ));
        }
        rig.check(&mut store, "a half-written group")?;
    }
    Ok(())
}

#[test]
fn a_half_written_group_over_the_share_completes_past_the_bound() {
    half_written(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_group_test_notices_each_defect_of_the_fallback() {
    for ev in [EvictMutants::FALLBACK_HOLDS, EvictMutants::FALLBACK_EVICTS] {
        assert!(half_written(ev).is_err(), "mutant {ev:#x} not noticed");
    }
}

/// After a mismatch (point 9; step 5): with cut 2 taken, the uploader's
/// check finds a mismatch and every held cut is abandoned. Every region
/// is named, so a write past the bound goes on by the fallback and is
/// not held, and a pass evicts nothing, until the delta (the next cut,
/// of every present block) commits and its release clears the names;
/// a pass then evicts. A write after the delta's instant and before its
/// release keeps its region named: with the share then at one chunk, a
/// pass evicts every chunk written but that one (#257's review).
fn after_mismatch(ev: u64) -> Result<(), String> {
    const DELTA: [u8; 32] = [0xc3; 32];
    let (mut rig, mut store, _control) = committed(1801, ev);
    store.allow_cache_eviction(true);
    rig.write(&mut store, 1, CHUNK, 1, 0x21);
    super::cuts::group(&mut store, 10, 8, 80);
    if store.abandon_all_cuts().is_empty() {
        return Err("no cut abandoned".into());
    }
    let regions = VOLUME_BLOCKS * BLOCK / super::cuts::TEST_INTENT_REGION;
    let named = store.intent_figures().ok_or("no intent map")?.named;
    if named != regions {
        return Err(format!("{named} regions named of {regions}"));
    }
    let share = image(&store);
    set_share(&mut store, share);
    let evicted = store.evict_figures().evicted;
    if !write_answered(&mut rig, &mut store, 2, (2 * CHUNK + 64, 64), 0x62)? {
        return Err(format!(
            "the write after the mismatch held: {:?}, {:?}",
            store.space_figures(),
            store.evict_figures()
        ));
    }
    store.allow_cache_eviction(true);
    let e = store.evict_figures();
    if e.past_bound == 0 || e.evicted != evicted || store.space_figures().writes_held_max != 0 {
        return Err(format!(
            "after the mismatch: {e:?}, {:?}",
            store.space_figures()
        ));
    }
    // The delta: cut 3, of every present block, committed and released.
    super::cuts::group(&mut store, 20, 9, 90);
    let number = store.held_cuts().last().ok_or("no cut held")?.number;
    if !store.cut_is_whole(number) {
        return Err(format!("cut {number} is not the delta"));
    }
    rig.remote.commit(&rig.model);
    // After the delta's instant: a block of chunk 4 rewritten, present
    // and allocating nothing.
    rig.write(&mut store, 3, 4 * CHUNK + 1, 1, 0x64);
    commit_as(&mut store, number, 9, DELTA);
    let named = store.intent_figures().ok_or("no intent map")?.named;
    if named == regions || store.evict_figures().evicted == evicted {
        return Err(format!(
            "after the delta: {named} named, {:?}",
            store.evict_figures()
        ));
    }
    set_share(&mut store, COUNTED);
    store.allow_cache_eviction(true);
    if present_of(&store, WRITTEN) != [4] {
        return Err(format!(
            "after the delta's release: present {:?}",
            present_of(&store, WRITTEN)
        ));
    }
    rig.check(&mut store, "after a mismatch")
}

#[test]
fn after_a_mismatch_writes_go_past_the_bound_until_the_delta_commits() {
    after_mismatch(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_mismatch_test_notices_a_mismatch_that_names_nothing() {
    assert!(after_mismatch(EvictMutants::MISMATCH_UNNAMED).is_err());
}

/// A write held by the bound is unaffected by a scrub's miss (M3.8,
/// step 6b; item 5 of the note's reasons for the read-ahead's cap hold
/// for the pass-through too): eviction not allowed and a write held by
/// the bound, a scrub passed through and a miss whose fetch object
/// storage holds back; a write that allocates nothing goes on, an
/// `allow_cache_eviction(true)` lets the held write go at once, with the
/// fetch still held; the miss is then answered with the base and stores
/// nothing, and every block reads as written, through the scrub (R9).
/// The planted defect waits for the fetch on the queue's thread.
fn scrub_beside_a_held_write(mutants: u8) -> Result<(), String> {
    let mut done = Vec::new();
    let (mut rig, mut store, control) = committed(1301, 0);
    store.plant_scrub(mutants);
    // Cut 2 held and the driver's check of it to come, so that the
    // bound holds the write (step 5).
    super::cuts::group(&mut store, 10, 8, 80);
    store.uploader_check_pending(true);
    let share = image(&store) + COUNTED / 2;
    set_share(&mut store, share);
    store.clock_mut().expect("a cache volume").stop_unarmed();
    let first = 6 * CHUNK + 64;
    store
        .submit(Request {
            id: RequestId(1),
            op: write_op(first, 128, 0x66),
        })
        .expect("submitted");
    for _ in 0..3 {
        store.space_timer();
        store.wait(&mut done, Duration::from_millis(5));
    }
    let f = store.space_figures();
    if (f.hold, f.writes_held) != (Some(Hold::Bound), 1) || !done.is_empty() {
        return Err(format!("not held: {f:?}, {done:?}"));
    }
    store.pass_scrub_through(true);
    control.hold(true);
    let x = 5 * CHUNK + 100;
    let began = std::time::Instant::now();
    store
        .submit(Request {
            id: RequestId(2),
            op: read_op(x, 1),
        })
        .expect("submitted");
    store
        .submit(Request {
            id: RequestId(3),
            op: write_op(CHUNK, 1, 0x31),
        })
        .expect("submitted");
    if !answered(&mut store, &mut done, 3) {
        return Err("the write that allocates nothing did not go on".into());
    }
    store.allow_cache_eviction(true);
    if !answered(&mut store, &mut done, 1) {
        return Err(format!("the held write: {:?}", store.space_figures()));
    }
    if began.elapsed() > Duration::from_secs(2) {
        return Err(format!(
            "the held write went on after {:?}",
            began.elapsed()
        ));
    }
    if done.iter().any(|c| c.id.0 == 2) {
        return Err("the miss was answered before its fetch".into());
    }
    control.hold(false);
    if !answered(&mut store, &mut done, 2) {
        return Err("the miss was not answered".into());
    }
    let at = done.iter().position(|c| c.id.0 == 2).expect("there");
    let read = done.remove(at);
    let mut want = vec![0; BLOCK_USIZE];
    base_block(x, &mut want);
    if read.buf.map(|b| b.to_vec()) != Some(want) || present(&store, x) {
        return Err("the miss read other than the base, or was stored".into());
    }
    for block in first..first + 128 {
        rig.model.insert(block, 0x66);
    }
    rig.model.insert(CHUNK, 0x31);
    rig.check(&mut store, "beside a held write")
}

#[test]
fn a_scrubs_miss_leaves_a_write_held_by_the_bound_as_it_was() {
    scrub_beside_a_held_write(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_held_write_test_notices_a_miss_that_waits_for_its_fetch() {
    assert!(scrub_beside_a_held_write(crate::inplace::cache::ScrubMutants::WAITS).is_err());
}

/// Content kept of a fetch passed through covers its chunks against
/// eviction, as a fetch under way does (M3.8, step 6b; #264's review,
/// B1), though no waiting read is on them: the kept content is a whole
/// fetch, and can be wider than the waiting read that keeps it. A scrub
/// passed through; a miss `R1` over blocks 1784..1800 (the last 8 of
/// chunk 6, the first 8 of chunk 7, all absent) is fetched as one,
/// passed through and answered from that content `K`, while a miss `R2`
/// over 1799..1802 waits on a fetch of 1800..1802 that object storage
/// holds back, and keeps `K`. Block 1788 (chunk 6, which no waiting read
/// covers) is written, cut 2 taken, committed and released, its marks
/// firm; a pass with the share at 0 must not evict chunk 6, for a read
/// of 1788 after it would find the block absent and inside `K`, and be
/// answered with the base `K` was fetched from, not the write
/// acknowledged before it (R9). Block 1788 reads as written, before and
/// after `R2` is answered. The planted defect leaves `K` out of
/// [`Cache::fetches`](crate::inplace::cache).
fn kept_content_covers(mutants: u8) -> Result<(), String> {
    const NEWER: [u8; 32] = [0xc2; 32];
    let mut done = Vec::new();
    let (mut rig, mut store, control) = committed(1401, 0);
    store.plant_scrub(mutants);
    let (first, held, w) = (6 * CHUNK + CHUNK - 8, 7 * CHUNK + 9, 6 * CHUNK + CHUNK - 4);
    if !store.present_runs(first, 18).is_empty() {
        return Err(format!(
            "blocks {first}..{} not all absent: {:?}",
            first + 18,
            store.present_runs(first, 18)
        ));
    }
    store.pass_scrub_through(true);
    control.hold(true);
    control.hold_block(held, true);
    store
        .submit(Request {
            id: RequestId(1),
            op: read_op(first, 16),
        })
        .expect("submitted");
    store
        .submit(Request {
            id: RequestId(2),
            op: read_op(first + 15, 3),
        })
        .expect("submitted");
    control.hold(false);
    if !answered(&mut store, &mut done, 1) {
        return Err(format!("R1 was not answered: {:?}", control.asked()));
    }
    if control.asked() != [(first, 16), (first + 16, 2)] || done.iter().any(|c| c.id.0 == 2) {
        return Err(format!("the fetches: {:?}, {done:?}", control.asked()));
    }
    let figures = store.cache_figures().expect("a cache volume");
    if figures.passed != 16 || present(&store, w) {
        return Err(format!("R1's fetch was not passed through: {figures:?}"));
    }
    rig.write(&mut store, 3, w, 1, 0xAB);
    super::cuts::group(&mut store, 10, 8, 80);
    commit_as(&mut store, 2, 8, NEWER);
    rig.remote.commit(&rig.model);
    assert!(run(&mut store, 4, Op::Flush).result.is_ok());
    set_share(&mut store, 0);
    store.allow_cache_eviction(true);
    for _ in 0..10 {
        store.wait(&mut done, Duration::from_millis(5));
    }
    if done.iter().any(|c| c.id.0 == 2) {
        return Err("R2 was answered before its fetch".into());
    }
    store
        .submit(Request {
            id: RequestId(5),
            op: read_op(w, 1),
        })
        .expect("submitted");
    if !answered(&mut store, &mut done, 5) {
        return Err("the read of the written block was not answered".into());
    }
    let at = done.iter().position(|c| c.id.0 == 5).expect("there");
    let read = done.remove(at);
    if read.result.is_err() || read.buf.map(|b| b.to_vec()) != Some(vec![0xAB; BLOCK_USIZE]) {
        return Err(format!(
            "block {w} read other than written, chunk 6 present: {}",
            !store.present_runs(6 * CHUNK, CHUNK).is_empty()
        ));
    }
    control.hold_block(held, false);
    if !answered(&mut store, &mut done, 2) {
        return Err("R2 was not answered".into());
    }
    rig.check(&mut store, "kept content")
}

#[test]
fn content_kept_of_a_fetch_passed_through_covers_its_chunks_against_eviction() {
    kept_content_covers(0).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_kept_content_test_notices_a_chunk_evicted_under_it() {
    assert!(kept_content_covers(crate::inplace::cache::ScrubMutants::EVICTS_KEPT).is_err());
}

/// Hydration of a bounded volume (M3.7): eviction is off while the
/// walk goes on, though the image is over its share and eviction is
/// allowed; once promoted, nothing is fetched and nothing evicted, and
/// every block reads as it was.
fn hydration_holds_eviction(mutants: u32) -> Result<(), String> {
    let (rig, mut store, control) = committed(1301, 0);
    store.plant_hydration(mutants);
    let before = store.evict_figures();
    store.hydrate(0).map_err(|e| format!("refused: {e}"))?;
    let share = share_for(&store, 2);
    set_share(&mut store, share);
    store.allow_cache_eviction(true);
    let mut at = std::time::Instant::now();
    let mut turns = 0;
    while store.hydrating() {
        let f = store.evict_figures();
        if (f.evicted, f.passes) != (before.evicted, before.passes) {
            return Err(format!("evicted while hydrating: {f:?}, before {before:?}"));
        }
        if turns > 4000 {
            return Err(format!("not promoted: {:?}", store.hydrate_figures()));
        }
        store.hydrate_turn(at);
        store.poll(&mut Vec::new());
        store.space_timer();
        at += Duration::from_millis(10);
        turns += 1;
    }
    let f = store.hydrate_figures();
    if f.state != HydrateState::Promoted || f.hydrated != VOLUME_BLOCKS {
        return Err(format!("{f:?}"));
    }
    let asked = control.asked().len();
    store.allow_cache_eviction(true);
    store.space_timer();
    rig.check(&mut store, "promoted")?;
    let e = store.evict_figures();
    if (e.evicted, e.passes) != (before.evicted, before.passes) || control.asked().len() != asked {
        return Err(format!(
            "after the promotion: {e:?}, fetched {:?}",
            &control.asked()[asked..]
        ));
    }
    Ok(())
}

#[test]
fn eviction_is_off_while_a_bounded_volume_hydrates_and_after_its_promotion() {
    hydration_holds_eviction(0).unwrap_or_else(|e| panic!("{e}"));
    let e = hydration_holds_eviction(HydrateMutants::EVICTS).expect_err("evicted, unnoticed");
    eprintln!("caught: {e}");
}

/// A bound too small to hold every block refuses hydration: the walk
/// would hold the foreground's writes with eviction off, and never
/// promote.
fn hydration_of_a_small_bound(mutants: u32) -> Result<(), String> {
    let (_rig, mut store, control) = committed(1302, 0);
    store.plant_hydration(mutants);
    let share = share_for(&store, 2);
    set_share(&mut store, share);
    match store.hydrate(0) {
        Err(e) if e.contains("cannot hold every block") => {}
        other => return Err(format!("taken: {other:?}")),
    }
    let asked = control.asked().len();
    if store.hydrating() || store.hydrate_turn(std::time::Instant::now()) {
        return Err("hydrating".into());
    }
    if control.asked().len() != asked {
        return Err("fetched".into());
    }
    Ok(())
}

#[test]
fn a_bound_too_small_for_every_block_refuses_hydration() {
    hydration_of_a_small_bound(0).unwrap_or_else(|e| panic!("{e}"));
    let e = hydration_of_a_small_bound(HydrateMutants::BOUND_UNCHECKED)
        .expect_err("a small bound taken, unnoticed");
    eprintln!("caught: {e}");
}

/// A `cache` volume notes no discard (M4.2, the lead's decision N5): a
/// committed hole could lie over a block that is then absent, which
/// eviction would take for what head holds. A discard of written blocks
/// is executed, counted among the discards, and noted nowhere: the next
/// cut holds none of them as discarded. Noted as on a `complete` volume
/// (the defect `DISCARD_ON_CACHE`), the cut holds them.
fn cache_discards(more: u32) -> (Vec<u64>, crate::inplace::DiscardFigures) {
    let (_rig, mut store, _control) = committed(70, 0);
    store.plant_more(more);
    let first = CHUNK;
    let done = run(
        &mut store,
        500,
        Op::Discard {
            offset: first * BLOCK,
            len: 4 * BLOCK,
        },
    );
    assert!(done.result.is_ok());
    super::cuts::group(&mut store, 600, 8, 80);
    let newest = store.held_cuts().last().map_or(0, |c| c.number);
    (store.cut_discarded(newest), store.discard_figures())
}

#[test]
fn a_cache_volume_notes_no_discard() {
    let (discarded, figures) = cache_discards(0);
    assert!(discarded.is_empty(), "{discarded:?}");
    assert_eq!((figures.ops, figures.blocks), (1, 0));
    let (discarded, figures) = cache_discards(MoreMutants::DISCARD_ON_CACHE);
    assert_eq!(discarded, [CHUNK, CHUNK + 1, CHUNK + 2, CHUNK + 3]);
    assert_eq!(figures.blocks, 4, "discards on a cache volume: not noticed");
}
