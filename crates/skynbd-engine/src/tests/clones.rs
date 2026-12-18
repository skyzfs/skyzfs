//! E-T15 and E-T16 (the engine plan's §5.1): a clone of an encrypted
//! volume made by `clone_volume_new` (§1.4): its superblock the source's
//! key fields and positions MACed for its own id, its `base` sealed for
//! it, the retry rule (Q12), and its reads of a base's segments opened
//! under the base's namespace (§1.6).

use std::sync::Arc;

use bytes::Bytes;
use skynbd_format::{CloneBase, FormatError, Superblock, UnverifiedSuperblock};
use skynbd_refs::{ObjectRefStore, RefStore};
use skynbd_store::{FaultOp, FaultStore, MemoryStore, ObjectStore, StoreError};
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_crypt::{make_passphrase_slot, LineageKey, Passphrase, SlotParams, SlotPosition};

use super::segments::{create_sealed, read_as_model, reopen, segment_keys, Rng};
use super::*;
use crate::{new_segment_id, Engine, EngineError};

type Result<T> = std::result::Result<T, String>;

const KIB: u64 = 1024;
/// F, the test key's frame size.
const F: u64 = 64 * KIB;
/// A stored frame: F and its tag.
const FS: u64 = F + 16;

/// `clone` made of `base` at `at` by `clone_volume_new`, with `k`, over a
/// sealed refs store of `store`.
async fn clone_of<S: ObjectStore + Clone>(
    store: &S,
    clone: VolumeId,
    base: VolumeId,
    at: CommitHash,
    k: &Arc<LineageKey>,
    cfg: EngineConfig,
) -> std::result::Result<Engine<S, ObjectRefStore<S>>, EngineError> {
    let refs = ObjectRefStore::sealed(store.clone(), Arc::clone(k));
    Engine::clone_volume_new(store.clone(), refs, clone, SIZE, base, at, cfg).await
}

/// `data` written at `off` into `e` and into `model`.
fn write_both<S: ObjectStore, R: RefStore>(
    e: &mut Engine<S, R>,
    model: &mut [u8],
    off: u64,
    data: &[u8],
) -> Result<()> {
    named("a write", e.write(off, data))?;
    model[off as usize..off as usize + data.len()].copy_from_slice(data);
    Ok(())
}

/// `e` read whole, and frame by frame, as `model` says.
async fn reads_as<S: ObjectStore, R: RefStore>(
    e: &Engine<S, R>,
    model: &[u8],
    at: &str,
) -> Result<()> {
    read_as_model(e, 0, SIZE, model, at).await?;
    for off in (0..SIZE).step_by(F as usize) {
        read_as_model(e, off, F, model, at).await?;
    }
    Ok(())
}

// ------------------------------------------------------------- E-T15

/// E-T15 (the note's tests 12 and 3, the engine's half): a clone of a
/// written encrypted base, and a clone of that clone, read every block
/// as their base does, the base's segments opened under the base's
/// namespace and the clone's own under its own; one segment id with equal
/// plaintext under two namespaces stores different bodies, tags aside.
pub(super) fn check_a_clone_reads_its_bases_segments_in_the_bases_namespace() -> Result<()> {
    run(async {
        let k = key();
        let store = MemoryStore::new();
        let (a, b, c) = (vol(0x60), vol(0x70), vol(0x80));
        let cfg = EngineConfig {
            segment_max_bytes: 150 * KIB,
            ..sealed_cfg(&k)
        };
        let mut rng = Rng::new(15);

        let mut base = create_sealed(&store, a, &k, cfg.clone()).await?;
        let mut model = vec![0u8; SIZE as usize];
        for (off, len) in [
            (0, 200 * KIB),
            (300 * KIB, 100 * KIB),
            (700 * KIB, 130 * KIB),
        ] {
            write_both(&mut base, &mut model, off, &rng.bytes(len as usize))?;
        }
        named("the base's commit", base.commit(CommitKind::Flush).await)?;
        let a_head = base.head_commit_hash();
        // The control: the base reads its own segments.
        reads_as(&base, &model, "the base").await?;

        let mut b_engine = named(
            "a clone of the base",
            clone_of(&store, b, a, a_head, &k, cfg.clone()).await,
        )?;
        reads_as(&b_engine, &model, "a clone of a written base").await?;

        // The clone's own writes, over the base's and beside them.
        write_both(
            &mut b_engine,
            &mut model,
            100 * KIB,
            &rng.bytes(150 * KIB as usize),
        )?;
        write_both(
            &mut b_engine,
            &mut model,
            900 * KIB,
            &rng.bytes(64 * KIB as usize),
        )?;
        named(
            "the clone's commit",
            b_engine.commit(CommitKind::Flush).await,
        )?;
        if segment_keys(&store, b).await?.is_empty() {
            return Err("the clone wrote no segment of its own".into());
        }
        let b_head = b_engine.head_commit_hash();
        let b_engine = reopen(&store, b, &k, cfg.clone()).await?;
        reads_as(&b_engine, &model, "the clone reopened").await?;

        let c_engine = named(
            "a clone of the clone",
            clone_of(&store, c, b, b_head, &k, cfg.clone()).await,
        )?;
        reads_as(&c_engine, &model, "a clone of the clone").await?;
        let c_engine = reopen(&store, c, &k, cfg.clone()).await?;
        reads_as(&c_engine, &model, "the clone of the clone reopened").await?;

        // One segment id, equal plaintext, two namespaces: two bodies.
        let id = named("a segment id", new_segment_id())?;
        let plain = Bytes::from(rng.bytes(150 * KIB as usize));
        named("the base's segment", base.put_segment(id, &plain).await)?;
        named(
            "the clone's segment",
            b_engine.put_segment(id, &plain).await,
        )?;
        let in_a = named("in a", store.get(&keys::segment(a, id), None).await)?;
        let in_b = named("in b", store.get(&keys::segment(b, id), None).await)?;
        if in_a.len() != in_b.len() {
            return Err(format!(
                "two namespaces: {} and {} bytes",
                in_a.len(),
                in_b.len()
            ));
        }
        for (n, (fa, fb)) in in_a
            .chunks(FS as usize)
            .zip(in_b.chunks(FS as usize))
            .enumerate()
        {
            let body = fa.len() - 16;
            if fa[..body] == fb[..body] {
                return Err(format!(
                    "two namespaces: frame {n}'s body is the same, only its tag differs"
                ));
            }
        }
        Ok(())
    })
}

#[test]
fn a_clone_reads_its_bases_segments_in_the_bases_namespace() {
    if let Err(why) = check_a_clone_reads_its_bases_segments_in_the_bases_namespace() {
        panic!("{why}");
    }
}

// ------------------------------------------------------------- E-T16

/// The SSUP v3 bytes the key fields and the eight positions are in
/// (`superblock3.rs`'s layout): suite at 50 to the MAC at 1099.
const KEY_FIELDS: std::ops::Range<usize> = 50..1099;

/// `vol`'s `sb/0` in `store`.
async fn sb_of<S: ObjectStore>(store: &S, vol: VolumeId) -> Result<Vec<u8>> {
    Ok(named("a sb/0", store.get(&keys::superblock(vol, 0), None).await)?.to_vec())
}

/// Whether `vol`'s clone base is in `store`.
async fn has_base<S: ObjectStore>(store: &S, vol: VolumeId) -> Result<bool> {
    named("a base", store.exists(&keys::clone_base(vol)).await)
}

/// `bytes` verified as `vol`'s superblock under `k`.
fn verified(
    bytes: &[u8],
    k: &LineageKey,
    vol: VolumeId,
) -> std::result::Result<skynbd_format::VerifiedSuperblock, FormatError> {
    UnverifiedSuperblock::parse(bytes)?.verify(k, vol, None)
}

/// E-T16 (the note's tests 12 and 8): the clone's `sb/0` verifies under
/// its own id and not its source's, with the source's key fields and
/// positions byte for byte; its `base` is sealed for it, and another
/// clone's sealed `base` of the lineage copied in is refused at open;
/// `clone_volume` with a key is refused; a clone cut off after its
/// `sb/0` or after its `base` goes on when retried, also after a slot
/// change of its source between the attempts (Q12); a `sb/0` there that
/// is not this clone's is `VolumeExists`, and no base is written.
pub(super) fn check_a_clones_superblock_and_base_are_its_own() -> Result<()> {
    run(async {
        let k = key();
        let rec = Recording::new();
        let fault = FaultStore::new(rec.clone());
        let cfg = sealed_cfg(&k);
        let a = vol(0x60);
        let mut base = create_sealed(&fault, a, &k, cfg.clone()).await?;
        let mut model = vec![0u8; SIZE as usize];
        write_both(
            &mut base,
            &mut model,
            64 * KIB,
            &Rng::new(16).bytes(100 * KIB as usize),
        )?;
        named("the base's commit", base.commit(CommitKind::Flush).await)?;
        let a_head = base.head_commit_hash();
        let a_sb = sb_of(&rec.inner, a).await?;

        // The clone's superblock and base.
        let b = vol(0x70);
        let b_engine = named(
            "a clone",
            clone_of(&fault, b, a, a_head, &k, cfg.clone()).await,
        )?;
        reads_as(&b_engine, &model, "a clone").await?;
        let b_sb = sb_of(&rec.inner, b).await?;
        let vb = verified(&b_sb, &k, b)
            .map_err(|e| format!("the clone's sb/0 under the clone's id: {e:?}"))?;
        if verified(&b_sb, &k, a).is_ok() {
            return Err("the clone's sb/0 verifies under the source's id".into());
        }
        let p = vb.plain();
        if (p.vol_id, p.size, p.format_major, p.shard_bytes) != (b, SIZE, 1, SHARD) {
            return Err(format!("the clone's sb/0: plain fields {p:?}"));
        }
        if b_sb.get(KEY_FIELDS) != a_sb.get(KEY_FIELDS) {
            return Err("the clone's key fields and positions are not its source's bytes".into());
        }
        let b_base = named(
            "the clone's base",
            rec.inner.get(&keys::clone_base(b), None).await,
        )?;
        match CloneBase::open_sealed(&b_base, &k, b) {
            Ok(cb) if (cb.base_vol, cb.base_commit) == (a, a_head) => {}
            other => return Err(format!("the clone's base, opened for it: {other:?}")),
        }
        if CloneBase::open_sealed(&b_base, &k, vol(0x80)).is_ok() {
            return Err("the clone's base opens for another clone".into());
        }
        if !matches!(
            CloneBase::decode(&b_base),
            Err(FormatError::SealedWherePlain { .. })
        ) {
            return Err("the clone's base is not sealed".into());
        }

        // Another clone's sealed base of the lineage copied in.
        let c = vol(0x80);
        named(
            "a second clone",
            clone_of(&fault, c, a, a_head, &k, cfg.clone()).await,
        )?;
        let c_base = named("its base", rec.inner.get(&keys::clone_base(c), None).await)?;
        put(&rec.inner, &keys::clone_base(c), b_base.to_vec()).await?;
        let refs = ObjectRefStore::sealed(fault.clone(), Arc::clone(&k));
        let got = Engine::open(fault.clone(), refs, c, cfg.clone()).await;
        if !matches!(got, Err(EngineError::Format(_))) {
            return Err(format!(
                "another clone's base copied in: Open: {:?}",
                got.map(|e| e.head_commit_hash())
            ));
        }
        put(&rec.inner, &keys::clone_base(c), c_base.to_vec()).await?;
        reopen(&fault, c, &k, cfg.clone()).await?;

        // clone_volume with a key.
        rec.clear();
        let refs = ObjectRefStore::sealed(fault.clone(), Arc::clone(&k));
        let got =
            Engine::clone_volume(fault.clone(), refs, vol(0x90), SIZE, a, a_head, cfg.clone())
                .await;
        if !matches!(got, Err(EngineError::Encrypted(_))) || !rec.log().is_empty() {
            return Err(format!(
                "clone_volume with a key: {:?}; requests {:?}",
                got.map(|e| e.head_commit_hash()),
                rec.log()
            ));
        }

        // Cut off after its sb/0, and after its base: each goes on.
        let commits = |v: VolumeId| format!("{}commit/", keys::volume_prefix(v));
        for (what, v, cut) in [
            ("after its sb/0", vol(0x90), keys::clone_base(vol(0x90))),
            ("after its base", vol(0xa0), commits(vol(0xa0))),
        ] {
            fault.arm(FaultOp::Put, &cut, 0).await;
            let got = clone_of(&fault, v, a, a_head, &k, cfg.clone()).await;
            fault.disarm().await;
            if !matches!(got, Err(EngineError::Store(StoreError::Backend(_)))) {
                return Err(format!(
                    "cut off {what}: {:?}",
                    got.map(|e| e.head_commit_hash())
                ));
            }
            let first = sb_of(&rec.inner, v).await?;
            let base_there = has_base(&rec.inner, v).await?;
            if base_there != (what == "after its base") {
                return Err(format!("cut off {what}: a base there: {base_there}"));
            }
            let e = clone_of(&fault, v, a, a_head, &k, cfg.clone())
                .await
                .map_err(|e| format!("cut off {what}, retried: {e:?}"))?;
            reads_as(&e, &model, &format!("cut off {what}, retried")).await?;
            if sb_of(&rec.inner, v).await? != first {
                return Err(format!(
                    "cut off {what}, retried: its sb/0 was written again"
                ));
            }
            reopen(&fault, v, &k, cfg.clone()).await?;
        }

        // Cut off after its sb/0, the source's slots changed, retried.
        let f = vol(0xb0);
        fault.arm(FaultOp::Put, &keys::clone_base(f), 0).await;
        let got = clone_of(&fault, f, a, a_head, &k, cfg.clone()).await;
        fault.disarm().await;
        if got.is_ok() {
            return Err("cut off before a slot change: the clone landed".into());
        }
        let first = sb_of(&rec.inner, f).await?;
        let at = SlotPosition::new(1).ok_or("position 1")?;
        let pass = Passphrase::new(b"a second passphrase".to_vec());
        let slot = named(
            "a second slot",
            make_passphrase_slot(&Stand, &pass, &k, at, SlotParams::DEFAULT),
        )?;
        let va = named("the source's sb/0", verified(&a_sb, &k, a))?;
        let changed = named("a slot change", va.change_slot(&k, a, at, Some(slot)))?;
        put(&rec.inner, &keys::superblock(a, 0), changed.clone()).await?;
        let e = clone_of(&fault, f, a, a_head, &k, cfg.clone())
            .await
            .map_err(|e| format!("cut off, a slot change, retried: {e:?}"))?;
        reads_as(&e, &model, "cut off, a slot change, retried").await?;
        if sb_of(&rec.inner, f).await? != first {
            return Err("cut off, a slot change, retried: its sb/0 was written again".into());
        }
        reopen(&fault, f, &k, cfg.clone()).await?;
        // A clone made after the change has its source's new positions
        // and generation.
        let g = vol(0xc0);
        named(
            "a clone after the change",
            clone_of(&fault, g, a, a_head, &k, cfg.clone()).await,
        )?;
        let g_sb = sb_of(&rec.inner, g).await?;
        let vg = named("its sb/0", verified(&g_sb, &k, g))?;
        if g_sb.get(KEY_FIELDS) != changed.get(KEY_FIELDS) || vg.generation() != 2 {
            return Err(format!(
                "a clone after the change: generation {}, its source's positions {}",
                vg.generation(),
                g_sb.get(KEY_FIELDS) == changed.get(KEY_FIELDS)
            ));
        }

        // A sb/0 there that is not this clone's: refused, no base.
        let h = vol(0xd0);
        let other_key = key_of(0x80, 0x40, 1);
        let vc = named("the changed sb/0", verified(&changed, &k, a))?;
        let wider = Superblock {
            size: 2 * SIZE,
            ..plain(h)
        };
        let theirs = [
            (
                "a clone's sb/0 of another size",
                named("a wider clone's sb/0", vc.for_clone(&k, wider))?,
            ),
            ("another VK's sb/0", sealed_sb(&other_key, h)),
            ("a plain sb/0", plain_sb(h)),
        ];
        for (what, sb) in theirs {
            put(&rec.inner, &keys::superblock(h, 0), sb).await?;
            let got = clone_of(&fault, h, a, a_head, &k, cfg.clone()).await;
            if !matches!(got, Err(EngineError::VolumeExists(_))) || has_base(&rec.inner, h).await? {
                return Err(format!(
                    "{what} there: {:?}",
                    got.map(|e| e.head_commit_hash())
                ));
            }
        }
        Ok(())
    })
}

#[test]
fn a_clones_superblock_and_base_are_its_own() {
    if let Err(why) = check_a_clones_superblock_and_base_are_its_own() {
        panic!("{why}");
    }
}
