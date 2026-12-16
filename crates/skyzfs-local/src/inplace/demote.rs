//! Demotion of a `complete` volume to `cache` (work package M3.7, its
//! second part; the M3 notes' N2, "Promotion (M3.7)": "Demotion
//! (`complete` to `cache`) builds a map with every block present
//! first"). Offline: the volume is not served (the caller holds its
//! lock and has seen no device under it, `skyzfsd demote`).
//!
//! A demoted volume holds every block, as before: nothing is read from
//! object storage until a block is evicted, which a bound (given here,
//! as `clone --bound` gives one) lets the store do once it is allowed.
//! What eviction gives up is read back from the present map's base,
//! so the base must hold what the image holds wherever eviction may
//! act. Eviction acts only on chunks whose intent region is clear (N1),
//! and a clear region holds the newest cut committed by this volume
//! (`intent.rs`). So the base is head, and only where head is that cut.
//!
//! # What is checked ([`demotable`]), each refusal changing nothing
//!
//! - The volume file says `complete` ([`NotDemotable::NotComplete`]).
//! - The volume is not marked failed ([`NotDemotable::Failed`]): a start
//!   that acknowledges the failure comes first.
//! - The intent map (`intent.map`) is there, whole, this volume's, kept
//!   by the last start (it names the token in `volume.start`: no start
//!   that did not keep it came after, so every write since its base set
//!   its bit), names a committed cut, and names no region
//!   ([`NotDemotable::NotUploaded`]): every block of the image is that
//!   cut's.
//!
//! The caller then reads head and head's row from object storage, and
//! demotes only where the row names that same cut and head is the
//! row's commit: head is then this volume's newest commit, whose content
//! is the image's, and it is the base ([`Demotion::base`]).
//!
//! # The steps ([`Step`]), each a kill point of the test build
//!
//! 1. **Token**: the intent map's header names a new start token, and
//!    the map names every region (M4.2), written and the file synced,
//!    then the token is written to `volume.start`, synced. The held
//!    cuts' state of the last serve was made for a `complete` volume (a
//!    state assumes its volume's policy for good: `state.rs`,
//!    `present_only`), and the new token keeps the next start from
//!    taking it up; the intent map, re-stamped, is taken up all the
//!    same. The re-stamp is sound: nothing wrote the image since the
//!    last start that kept the map, and nothing does here.
//!
//!    Every region is named because head may hold holes of discards
//!    (M4.2: a `complete` volume's cut carries a discarded block as a
//!    zero extent) over blocks the image still holds with their trimmed
//!    content. Eviction takes a present block that no map names for
//!    what head holds, which for such a block it is not, and a rewound
//!    pool (`-T`) may read it. Named, every region keeps every chunk
//!    from eviction (`candidate` in `evict.rs`), and the next start
//!    counts every present block in its open map: the first cut of the
//!    `cache` volume carries every block's content, one whole upload,
//!    and eviction waits until that cut is committed and let go, which
//!    clears the names. The start check and a cut's check allow
//!    eviction before that (the upload driver), so the names, not the
//!    allowance, are what hold it: the mismatch's mechanism
//!    (`name_every_region_at_mismatch` in `evict.rs`), the lead's
//!    decision (a) of the M4.2 plan.
//!
//!    A death inside this step, between its two writes (the kill point
//!    is after both), leaves the map under the new token and
//!    `volume.start` under the old one, and the volume `complete`.
//!    [`demotable`] then refuses, the map not kept by the last start
//!    (`Distrust::Token` of `intent.rs`, exit 2 in `skyzfsd demote`), and
//!    changes nothing: `demote` run again does not end such a demotion.
//!    The next start serves the volume `complete`, every block as
//!    before. It distrusts the map and begins it anew, every region
//!    named and no committed cut. In the same boot it takes up the held
//!    cuts' state, which names the old token and was made for this
//!    `complete` volume, so its first cut is a delta; in a later boot it
//!    begins the state anew and its first cut is whole, an upload of
//!    every block. No block is lost either way. `demote` is then
//!    refused until a cut taken since that start is committed and let
//!    go, as for any volume served after its last upload. A power cut
//!    before the map's sync leaves its header as it was (nothing
//!    changed), re-stamped (as above) or torn, which is distrusted and
//!    refused the same way.
//!
//!    A demotion stopped after this step, while the volume is still
//!    `complete`, is refused too (M4.2): the map names every region
//!    ([`NotDemotable::NotUploaded`]), the next serve uploads every
//!    block as `complete`, and `demote` runs once a cut taken since is
//!    committed and let go.
//! 2. **Map**: `present.map` written with every block present and firm,
//!    in no boot, its base the head given; a map left by an earlier
//!    demotion cut short is removed first.
//! 3. **Synced**: the map synced, and the directory.
//! 4. **New**: the volume file of the `cache` volume, with the bound
//!    given, written as `volume.new` and synced.
//! 5. **Rename**: `volume.new` renamed over `volume`.
//! 6. **Sync**: the directory synced: the volume is `cache`.
//!
//! A death before the rename is durable leaves the volume `complete`,
//! with a map file that its next open removes (`start.rs`: a `complete`
//! volume's `present.map` is stale, whoever left it), so a half-made map
//! is never read as a live one: the volume file says `cache` only once
//! the map is whole and durable. A death after it leaves a `cache`
//! volume with every block present. Either is whole, and every block
//! reads as before. A demotion stopped after a step, while the volume
//! is still `complete`, is not ended by [`demote`] run again (M4.2):
//! the map names every region, so [`demotable`] refuses until a cut
//! taken since is committed and let go. One cut off inside step 1 is
//! refused as well (above).

use std::io;
use std::ops::ControlFlow;

use skyzfs_blk::BLOCK_SIZE;

use super::intent::{self, IntentMap};
use super::present::{PresentMap, Shape, CHUNK_BLOCKS};
use super::{CommittedCut, Mutants, PRESENT_NAME};
use crate::io::{Dir, File};
use crate::volume::{
    start_token, write_start_token, Bound, Policy, Volume, MARKER_NAME, VOLUME_NAME,
    VOLUME_NEW_NAME,
};

/// A step of the demotion ([module docs](self)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The intent map re-stamped and the new start token written.
    Token,
    /// The present map written, not synced.
    Map,
    /// The map and the directory synced.
    Synced,
    /// `volume.new` written and synced.
    New,
    /// It is renamed over `volume`.
    Rename,
    /// The directory synced: the volume is `cache`.
    Sync,
}

impl Step {
    /// Every step, in the order a demotion takes them.
    pub const ALL: [Step; 6] = [
        Step::Token,
        Step::Map,
        Step::Synced,
        Step::New,
        Step::Rename,
        Step::Sync,
    ];

    /// Its name, as `skyzfsd demote --kill-at-demote` takes it.
    pub fn name(self) -> &'static str {
        match self {
            Step::Token => "token",
            Step::Map => "map",
            Step::Synced => "synced",
            Step::New => "new",
            Step::Rename => "rename",
            Step::Sync => "sync",
        }
    }

    /// The step named `name`.
    pub fn named(name: &str) -> Option<Step> {
        Step::ALL.into_iter().find(|step| step.name() == name)
    }
}

/// What the demotion is told after each step: `Break` stops it there
/// (the test build's kill point, and the tests').
pub type Reached<'a> = &'a mut dyn FnMut(Step) -> ControlFlow<()>;

/// A plant of `skyzfsd demote --plant NAME` (test build): one rule of
/// the demotion broken on purpose, for a rig to show its check catches
/// it. Each sets one of the defects the tests plant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plant {
    /// `demote-switch-first`: the volume file says `cache` before the
    /// map is synced (the map's sync comes after the directory's).
    SwitchFirst,
    /// `demote-block-absent`: the map is made with block 0 absent.
    BlockAbsent,
    /// `demote-named-taken`: a volume whose intent map names regions
    /// (writes not uploaded, held cuts) is demoted all the same.
    NamedTaken,
    /// `demote-unnamed` (M4.2): step 1 re-stamps the intent map without
    /// naming every region, so eviction may take a block under a hole
    /// of a discard in head for what head holds.
    Unnamed,
}

impl Plant {
    /// Every plant.
    pub const ALL: [Plant; 4] = [
        Plant::SwitchFirst,
        Plant::BlockAbsent,
        Plant::NamedTaken,
        Plant::Unnamed,
    ];

    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            Plant::SwitchFirst => "demote-switch-first",
            Plant::BlockAbsent => "demote-block-absent",
            Plant::NamedTaken => "demote-named-taken",
            Plant::Unnamed => "demote-unnamed",
        }
    }

    /// The plant named `name`.
    pub fn named(name: &str) -> Option<Plant> {
        Plant::ALL.into_iter().find(|plant| plant.name() == name)
    }

    #[cfg(any(test, feature = "test-hooks"))]
    fn bit(self) -> u8 {
        match self {
            Plant::SwitchFirst => DemoteMutants::SWITCH_FIRST,
            Plant::BlockAbsent => DemoteMutants::BLOCK_ABSENT,
            Plant::NamedTaken => DemoteMutants::NAMED_TAKEN,
            Plant::Unnamed => DemoteMutants::UNNAMED,
        }
    }
}

/// Defects of the demotion, for the tests that show each rule is
/// tested.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DemoteMutants(pub(crate) u8);

impl DemoteMutants {
    /// The volume file is switched before the map is synced.
    pub(crate) const SWITCH_FIRST: u8 = 1 << 0;
    /// The map is made with block 0 absent.
    pub(crate) const BLOCK_ABSENT: u8 = 1 << 1;
    /// An intent map that names regions is taken.
    pub(crate) const NAMED_TAKEN: u8 = 1 << 2;
    /// An intent map kept by a start before the last is taken.
    pub(crate) const UNTRUSTED_TAKEN: u8 = 1 << 3;
    /// No new start token: the held cuts' state of the last serve is
    /// taken up by the next start.
    pub(crate) const TOKEN_KEPT: u8 = 1 << 4;
    /// The new start token is written, and the intent map is not
    /// re-stamped with it: the next start does not take the map up.
    pub(crate) const INTENT_NOT_STAMPED: u8 = 1 << 5;
    /// Step 1 re-stamps the intent map without naming every region
    /// (M4.2).
    pub(crate) const UNNAMED: u8 = 1 << 6;

    fn has(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn of(plants: &[Plant]) -> Self {
        Self(plants.iter().fold(0, |bits, plant| bits | plant.bit()))
    }
}

/// Why a volume is not demoted ([`demotable`]). Nothing was changed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotDemotable {
    /// The volume file says `cache`.
    #[error("it is a cache volume already")]
    NotComplete,
    /// The volume is marked failed.
    #[error(
        "the volume is marked failed ({MARKER_NAME}): serve it with --acknowledge-failure \
         first, and let its uploads catch up"
    )]
    Failed,
    /// Its intent map does not show every block uploaded.
    #[error(
        "{0}: so the image is not known to be a committed cut's. Serve it, with its uploads, \
         until every cut is up and the status names no region (intent_named 0), then stop it"
    )]
    NotUploaded(String),
    /// Anything else: the volume file, the directory.
    #[error("{0}")]
    Other(String),
}

/// What [`demotable`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Demotable {
    /// The volume file.
    pub volume: Volume,
    /// The cut the intent map names as committed: the image's content.
    /// Head's row must name it, and head must be the row's commit.
    pub committed: CommittedCut,
}

impl Demotable {
    /// The volume's blocks.
    pub fn blocks(&self) -> u64 {
        self.volume.size / BLOCK_SIZE
    }
}

/// What the demotion makes the volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Demotion {
    /// The present map's base: head, which the caller found to be the
    /// commit of [`Demotable::committed`].
    pub base: [u8; 32],
    /// The `cache` volume's bound; `None`: unbounded.
    pub bound: Option<Bound>,
}

/// What a bounded volume made by a demotion holds against its bound at
/// its first start ([`first_start`]): every block is present, so the
/// image can be over its share of the bound at once, where the bound is
/// under about the volume's size. Passes of eviction bring it down once
/// eviction is allowed (by the uploader's check at the start, where
/// head is still the base).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirstStart {
    /// N3's count of the image: every chunk whole, so the volume's
    /// bytes (a last chunk in part counts at least `CHUNK_COUNTED`).
    pub image: u64,
    /// The image's share of the bound: the bound less the copies' bound
    /// and the state, as the store counts them at a start
    /// (`evict.rs`, `image_and_share`), with the intent map in regions
    /// of 4 MiB, the default and the only region a bounded volume is
    /// counted with ([`super::bound::least`]).
    pub share: u64,
}

impl FirstStart {
    /// How far the image is over its share, 0 where within it.
    pub fn over(&self) -> u64 {
        self.image.saturating_sub(self.share)
    }
}

/// What a `cache` volume of `size` bytes with every block present holds
/// against `bound` at its first start ([`FirstStart`]).
pub fn first_start(size: u64, bound: Bound) -> FirstStart {
    let blocks = size / BLOCK_SIZE;
    let whole = blocks / CHUNK_BLOCKS * CHUNK_BLOCKS * BLOCK_SIZE;
    let rest = blocks % CHUNK_BLOCKS;
    let image = whole
        + if rest > 0 {
            (rest * BLOCK_SIZE).max(super::bound::CHUNK_COUNTED)
        } else {
            0
        };
    let least = super::bound::least(size, bound.dirty_data_max);
    FirstStart {
        image,
        share: bound
            .bytes
            .saturating_sub(least.copies)
            .saturating_sub(least.state),
    }
}

/// How the demotion ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Demoted {
    /// The volume is `cache`, every block present.
    Done,
    /// Stopped after this step ([`Reached`]).
    Stopped(Step),
}

/// Whether the volume in `dir` may be demoted ([module docs](self)).
/// Reads only.
pub fn demotable<D: Dir>(dir: &D) -> Result<Demotable, NotDemotable> {
    demotable_with(dir, DemoteMutants::default())
}

/// [`demotable`] with `plants` planted (`skyzfsd demote --plant`).
#[cfg(any(test, feature = "test-hooks"))]
pub fn demotable_planted<D: Dir>(dir: &D, plants: &[Plant]) -> Result<Demotable, NotDemotable> {
    demotable_with(dir, DemoteMutants::of(plants))
}

pub(crate) fn demotable_with<D: Dir>(
    dir: &D,
    mutants: DemoteMutants,
) -> Result<Demotable, NotDemotable> {
    let volume = Volume::read(dir).map_err(|e| NotDemotable::Other(e.to_string()))?;
    if volume.policy != Policy::Complete {
        return Err(NotDemotable::NotComplete);
    }
    let names = dir
        .list()
        .map_err(|e| NotDemotable::Other(format!("listing the directory: {e}")))?;
    if names.iter().any(|name| name == MARKER_NAME) {
        return Err(NotDemotable::Failed);
    }
    let map = read_intent(dir, &volume).map_err(NotDemotable::NotUploaded)?;
    let trusted = map.trust(start_token(dir));
    let committed = match (trusted, map.base()) {
        (Ok(()), Some(base)) => base,
        (Err(intent::Distrust::Token), Some(base))
            if mutants.has(DemoteMutants::UNTRUSTED_TAKEN) =>
        {
            base
        }
        (Err(e), _) => return Err(NotDemotable::NotUploaded(e.to_string())),
        (Ok(()), None) => {
            return Err(NotDemotable::NotUploaded(
                intent::Distrust::NoBase.to_string(),
            ))
        }
    };
    let named = map.named_count();
    if named > 0 && !mutants.has(DemoteMutants::NAMED_TAKEN) {
        return Err(NotDemotable::NotUploaded(format!(
            "the intent map names {named} regions written since the newest cut committed, or \
             held in cuts not uploaded"
        )));
    }
    Ok(Demotable { volume, committed })
}

/// The intent map in `dir`, read as the file is, with the region size
/// its header names; why not, in words.
fn read_intent<D: Dir>(dir: &D, volume: &Volume) -> Result<IntentMap, String> {
    let file = match dir.open(intent::INTENT_NAME) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(intent::Distrust::Missing.to_string())
        }
        Err(e) => return Err(intent::Distrust::Unreadable(e.to_string()).to_string()),
    };
    let unreadable = |e: io::Error| intent::Distrust::Unreadable(e.to_string()).to_string();
    let len = file.len().map_err(unreadable)?;
    if len < intent::PAGE as u64 || len > 1 << 40 {
        return Err(intent::Distrust::Shape.to_string());
    }
    let mut bytes = vec![0u8; usize::try_from(len).map_err(|_| "too long".to_owned())?];
    file.read_at(0, &mut bytes).map_err(unreadable)?;
    let region_blocks = u64::from_le_bytes(bytes[32..40].try_into().unwrap_or([0; 8]));
    if region_blocks < 64 || !region_blocks.is_power_of_two() {
        return Err(intent::Distrust::Shape.to_string());
    }
    let shape = intent::Shape {
        identity: volume.identity,
        region_blocks,
        blocks: volume.size / BLOCK_SIZE,
    };
    IntentMap::read(&bytes, shape, Mutants::default()).map_err(|e| e.to_string())
}

/// Demote the volume of `found` as `demotion` says, `reached` told after
/// each step ([module docs](self)). The caller holds the volume's lock,
/// and checked [`demotable`] under it.
pub fn demote<D: Dir>(
    dir: &D,
    found: &Demotable,
    demotion: &Demotion,
    reached: Reached<'_>,
) -> io::Result<Demoted> {
    demote_with(dir, found, demotion, reached, DemoteMutants::default())
}

/// [`demote`] with `plants` planted (`skyzfsd demote --plant`).
#[cfg(any(test, feature = "test-hooks"))]
pub fn demote_planted<D: Dir>(
    dir: &D,
    found: &Demotable,
    demotion: &Demotion,
    reached: Reached<'_>,
    plants: &[Plant],
) -> io::Result<Demoted> {
    demote_with(dir, found, demotion, reached, DemoteMutants::of(plants))
}

pub(crate) fn demote_with<D: Dir>(
    dir: &D,
    found: &Demotable,
    demotion: &Demotion,
    reached: Reached<'_>,
    m: DemoteMutants,
) -> io::Result<Demoted> {
    let volume = Volume::read(dir).map_err(|e| io::Error::other(e.to_string()))?;
    if volume != found.volume || volume.policy != Policy::Complete {
        return Err(io::Error::other(
            "the volume file is no longer the complete volume that was checked",
        ));
    }
    let demoted = Volume {
        policy: Policy::Cache,
        bound: demotion.bound,
        ..volume
    };
    if !demoted.valid() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the bound is not one a cache volume has",
        ));
    }
    macro_rules! step {
        ($step:expr) => {
            if reached($step).is_break() {
                return Ok(Demoted::Stopped($step));
            }
        };
    }
    // 1. The intent map re-stamped under a new start token, then the
    // token.
    if !m.has(DemoteMutants::TOKEN_KEPT) {
        let mut token = [0u8; 16];
        getrandom::fill(&mut token).map_err(|e| io::Error::other(e.to_string()))?;
        if !m.has(DemoteMutants::INTENT_NOT_STAMPED) {
            let mut map = read_intent(dir, &volume).map_err(io::Error::other)?;
            map.kept_by(token);
            if !m.has(DemoteMutants::UNNAMED) {
                map.set(0, volume.size / BLOCK_SIZE);
            }
            let mut file = dir.open(intent::INTENT_NAME)?;
            for (at, page) in map.write_begin() {
                file.write_at(at, &page)?;
            }
            file.sync()?;
        }
        write_start_token(dir, token)?;
    }
    step!(Step::Token);
    // 2. The map, every block present and firm.
    match dir.remove(PRESENT_NAME) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let blocks = volume.size / BLOCK_SIZE;
    let shape = Shape::for_volume(volume.identity, blocks);
    let mut map = PresentMap::new(shape, [0; 16], Mutants::default());
    map.set_base(demotion.base);
    let first = u64::from(m.has(DemoteMutants::BLOCK_ABSENT));
    map.mark(first, blocks - first).map_err(|full| {
        io::Error::other(format!(
            "no slot in the present map for chunk {}",
            full.chunk
        ))
    })?;
    let firming = map.firm_begin();
    map.firm(firming);
    let mut file = dir.create(PRESENT_NAME)?;
    file.extend(shape.file_len())?;
    for (at, page) in map.write_begin() {
        file.write_at(at, &page)?;
    }
    step!(Step::Map);
    // 3. Synced, the map and its name.
    let switch_first = m.has(DemoteMutants::SWITCH_FIRST);
    if !switch_first {
        file.sync()?;
        dir.sync()?;
        step!(Step::Synced);
    }
    // 4. The new volume file.
    match dir.remove(VOLUME_NEW_NAME) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut new = dir.create(VOLUME_NEW_NAME)?;
    new.write_at(0, &demoted.encode())?;
    new.sync()?;
    drop(new);
    step!(Step::New);
    // 5. Renamed.
    dir.rename(VOLUME_NEW_NAME, VOLUME_NAME)?;
    step!(Step::Rename);
    // 6. The directory synced.
    dir.sync()?;
    if switch_first {
        // The defect: the map made durable only now.
        step!(Step::Sync);
        file.sync()?;
        dir.sync()?;
        step!(Step::Synced);
        return Ok(Demoted::Done);
    }
    step!(Step::Sync);
    Ok(Demoted::Done)
}
