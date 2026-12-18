//! E-T5 to E-T9 (the engine plan's §5.1): the open order, the
//! expectation, the create on a reserved superblock, the chain, and the
//! free functions.

use std::sync::Arc;

use skynbd_format::{FormatError, SealedRefs, UnverifiedSuperblock};
use skynbd_refs::{refs_key, ObjectRefStore, RefStore};
use skynbd_store::{FaultOp, FaultStore, ObjectStore, Precondition, StoreError};
use skynbd_types::{CommitHash, VolumeId};
use skyzfs_crypt::LineageKey;

use super::*;
use crate::sweep::{fsck_exact, sweep_volume, Open, RootPolicy, RootSet, SweepEnd, SweepParams};
use crate::{commit_extents, fsck, Engine, EngineError};

type Result<T> = std::result::Result<T, String>;

/// The engine calls of the checks, each a request sequence to pin.
#[derive(Debug, Clone, Copy)]
enum Call {
    Open,
    OpenRef,
    OpenAtCommit,
    CloneNew,
}

const OPENS: [Call; 3] = [Call::Open, Call::OpenRef, Call::OpenAtCommit];

/// `call` on `vol` (the source, for a clone) with `commit` where it
/// takes one: the head of the engine it made.
async fn attempt<S, R>(
    call: Call,
    store: S,
    refs: R,
    v: VolumeId,
    commit: CommitHash,
    cfg: EngineConfig,
) -> std::result::Result<CommitHash, EngineError>
where
    S: ObjectStore,
    R: RefStore,
{
    let engine = match call {
        Call::Open => Engine::open(store, refs, v, cfg).await?,
        Call::OpenRef => Engine::open_ref(store, refs, v, "head", cfg).await?,
        Call::OpenAtCommit => Engine::open_at_commit(store, refs, v, commit, cfg).await?,
        Call::CloneNew => {
            Engine::clone_volume_new(store, refs, vol(0xf0), SIZE, v, commit, cfg).await?
        }
    };
    Ok(engine.head_commit_hash())
}

/// The request that GETs `vol`'s superblock.
fn get_sb(vol: VolumeId) -> String {
    format!("GET {}", keys::superblock(vol, 0))
}

/// The request that GETs `vol`'s clone base.
fn get_base(vol: VolumeId) -> String {
    format!("GET {}", keys::clone_base(vol))
}

/// The request that reads `vol`'s refs object.
fn get_refs(vol: VolumeId) -> String {
    format!("GETV {}", refs_key(vol))
}

// ------------------------------------------------------------- E-T5

/// E-T5 (the note's test 7, the engine's half): every open of an
/// encrypted volume, and `clone_volume_new` of one, asks first for the
/// GET of `sb/0`; one with a flipped bit, a plain one, or one MACed
/// under another VK makes no other request at all; and a chain's links
/// are each read with their superblock checked, in order, before the
/// refs GET.
pub(super) fn check_an_encrypted_open_reads_nothing_before_the_mac() -> Result<()> {
    run(async {
        let k = key();
        let store = Recording::new();
        let refs = Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&k)));
        let (a, b, c) = (vol(0x60), vol(0x70), vol(0x80));
        let (a_head, index) = make_root(&store.inner, &refs, a, sealed_sb(&k, a)).await?;
        let b_head = make_clone(
            &store.inner,
            &refs,
            b,
            sealed_sb(&k, b),
            sealed_base(&k, b, a, a_head),
            index,
        )
        .await?;
        let c_sb = sealed_sb(&k, c);
        let c_head = make_clone(
            &store.inner,
            &refs,
            c,
            c_sb.clone(),
            sealed_base(&k, c, b, b_head),
            index,
        )
        .await?;

        let mut flipped = c_sb.clone();
        flipped[30] ^= 1;
        let bad = [
            ("a flipped bit", flipped),
            ("a v2 superblock", plain_sb(c)),
            ("another VK's", sealed_sb(&key_of(0x80, 0x40, 1), c)),
        ];
        for (what, sb) in bad {
            put(&store.inner, &keys::superblock(c, 0), sb).await?;
            for call in [
                Call::Open,
                Call::OpenRef,
                Call::OpenAtCommit,
                Call::CloneNew,
            ] {
                store.clear();
                let got =
                    attempt(call, store.clone(), refs.clone(), c, c_head, sealed_cfg(&k)).await;
                let seen = store.log();
                if !matches!(got, Err(EngineError::Format(_))) || seen != [get_sb(c)] {
                    return Err(format!("{what}: {call:?}: {got:?}; requests {seen:?}"));
                }
            }
        }
        put(&store.inner, &keys::superblock(c, 0), c_sb).await?;

        let chain = [
            get_sb(c),
            get_base(c),
            get_sb(b),
            get_base(b),
            get_sb(a),
            get_base(a),
        ];
        for call in OPENS {
            store.clear();
            let got = attempt(call, store.clone(), refs.clone(), c, c_head, sealed_cfg(&k)).await;
            let seen = store.log();
            let next = match call {
                Call::OpenAtCommit => format!("GET {}", keys::commit(c, &c_head)),
                _ => get_refs(c),
            };
            if got.as_ref().ok() != Some(&c_head)
                || seen.get(..chain.len()) != Some(&chain[..])
                || seen.get(chain.len()) != Some(&next)
            {
                return Err(format!("the chain: {call:?}: {got:?}; requests {seen:?}"));
            }
        }
        store.clear();
        let got = attempt(
            Call::CloneNew,
            store.clone(),
            refs.clone(),
            c,
            c_head,
            sealed_cfg(&k),
        )
        .await;
        // A clone of c (step e4): the same reads, the source's chain each
        // superblock-checked, before anything else is asked or written.
        let seen = store.log();
        if got.is_err() || seen.get(..chain.len()) != Some(&chain[..]) {
            return Err(format!("the chain: CloneNew: {got:?}; requests {seen:?}"));
        }
        Ok(())
    })
}

#[test]
fn an_encrypted_open_reads_nothing_before_the_mac() {
    if let Err(why) = check_an_encrypted_open_reads_nothing_before_the_mac() {
        panic!("{why}");
    }
}

// ------------------------------------------------------------- E-T6

/// E-T6 (the note's test 10, the engine's half): the config, not the
/// bucket, chooses the decoder; `tuning()` keeps the key; and the refs
/// store's expectation must be the config's, checked before any request
/// (B2 of the plan's vet).
pub(super) fn check_the_expectation_is_the_configs() -> Result<()> {
    run(async {
        let k = key();
        let store = Recording::new();
        let sealed = Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&k)));
        let plain_refs = Arc::new(ObjectRefStore::new(store.clone()));
        let v = vol(0x60);
        let (v_head, _) = make_root(&store.inner, &sealed, v, sealed_sb(&k, v)).await?;

        let what = "a sealed config on its own volume";
        let got = attempt(
            Call::Open,
            store.clone(),
            sealed.clone(),
            v,
            v_head,
            sealed_cfg(&k),
        )
        .await;
        if got.as_ref().ok() != Some(&v_head) {
            return Err(format!("{what}: {got:?}"));
        }

        let what = "a plain config on SSUP v3";
        let got = attempt(
            Call::Open,
            store.clone(),
            plain_refs.clone(),
            v,
            v_head,
            EngineConfig::default(),
        )
        .await;
        if !matches!(
            got,
            Err(EngineError::Format(FormatError::SealedWherePlain { .. }))
        ) {
            return Err(format!("{what}: {got:?}"));
        }

        let w = vol(0x70);
        let (w_head, _) = make_root(&store.inner, &sealed, w, plain_sb(w)).await?;
        let what = "a sealed config on SSUP v2";
        let got = attempt(
            Call::Open,
            store.clone(),
            sealed.clone(),
            w,
            w_head,
            sealed_cfg(&k),
        )
        .await;
        if !matches!(
            got,
            Err(EngineError::Format(FormatError::PlainWhereSealed { .. }))
        ) {
            return Err(format!("{what}: {got:?}"));
        }

        let what = "a sealed config of another lineage";
        let other = key_of(0x00, 0x50, 1);
        let theirs = Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&other)));
        let got = attempt(
            Call::Open,
            store.clone(),
            theirs,
            v,
            v_head,
            sealed_cfg(&other),
        )
        .await;
        if !matches!(got, Err(EngineError::Format(FormatError::Crypt(_)))) {
            return Err(format!("{what}: {got:?}"));
        }

        let what = "tuning() of a sealed config";
        let tuned = sealed_cfg(&k).tuning();
        let got = attempt(Call::Open, store.clone(), sealed.clone(), v, v_head, tuned).await;
        if got.as_ref().ok() != Some(&v_head) {
            return Err(format!("{what}: {got:?}"));
        }

        // An encrypted volume whose refs object a bucket writer replaced
        // by an SREF v1 naming another head, which is a commit there.
        let x = vol(0x80);
        let (_, index) = make_root(&store.inner, &sealed, x, sealed_sb(&k, x)).await?;
        let theirs_head = commit_on(&store.inner, x, index, 7).await?;
        named("x's sealed refs", store.inner.delete(&refs_key(x)).await)?;
        named(
            "the bucket writer's SREF v1",
            plain_refs
                .compare_and_swap(x, "head", None, Some(theirs_head))
                .await,
        )?;
        let refused = |got: &std::result::Result<CommitHash, EngineError>, seen: &[String]| {
            matches!(got, Err(EngineError::RefsExpectation { .. })) && seen.is_empty()
        };
        let what = "a sealed engine over a plain refs store";
        for call in [
            Call::Open,
            Call::OpenRef,
            Call::OpenAtCommit,
            Call::CloneNew,
        ] {
            store.clear();
            let got = attempt(
                call,
                store.clone(),
                plain_refs.clone(),
                x,
                theirs_head,
                sealed_cfg(&k),
            )
            .await;
            let seen = store.log();
            if !refused(&got, &seen) {
                let at = match got {
                    Ok(head) if head == theirs_head => "opened at the SREF v1's head".to_string(),
                    other => format!("{other:?}"),
                };
                return Err(format!("{what}: {call:?}: {at}; requests {seen:?}"));
            }
        }
        store.clear();
        let reserved = sealed_sb(&k, vol(0xa0));
        let got = Engine::create_reserved(
            store.clone(),
            plain_refs.clone(),
            vol(0xa0),
            &reserved,
            sealed_cfg(&k),
        )
        .await
        .map(|e| e.head_commit_hash());
        if !refused(&got, &store.log()) {
            return Err(format!(
                "{what}: create_reserved: {got:?}; requests {:?}",
                store.log()
            ));
        }

        let what = "a plain engine over a sealed refs store";
        for call in [
            Call::Open,
            Call::OpenRef,
            Call::OpenAtCommit,
            Call::CloneNew,
        ] {
            store.clear();
            let got = attempt(
                call,
                store.clone(),
                sealed.clone(),
                v,
                v_head,
                EngineConfig::default(),
            )
            .await;
            if !refused(&got, &store.log()) {
                return Err(format!(
                    "{what}: {call:?}: {got:?}; requests {:?}",
                    store.log()
                ));
            }
        }
        store.clear();
        let got = Engine::create_volume(
            store.clone(),
            sealed.clone(),
            vol(0xb0),
            SIZE,
            EngineConfig::default(),
        )
        .await
        .map(|e| e.head_commit_hash());
        if !refused(&got, &store.log()) {
            return Err(format!(
                "{what}: create_volume: {got:?}; requests {:?}",
                store.log()
            ));
        }
        store.clear();
        let got = Engine::clone_volume(
            store.clone(),
            sealed.clone(),
            vol(0xb0),
            SIZE,
            v,
            v_head,
            EngineConfig::default(),
        )
        .await
        .map(|e| e.head_commit_hash());
        if !refused(&got, &store.log()) {
            return Err(format!(
                "{what}: clone_volume: {got:?}; requests {:?}",
                store.log()
            ));
        }

        for (what, theirs) in [
            ("another lineage's sealed refs store", key_of(0x00, 0x50, 1)),
            (
                "the lineage's refs store under another key id",
                key_of(0x00, 0x40, 2),
            ),
        ] {
            let theirs = Arc::new(ObjectRefStore::sealed(store.clone(), theirs));
            store.clear();
            let got = attempt(Call::Open, store.clone(), theirs, v, v_head, sealed_cfg(&k)).await;
            if !refused(&got, &store.log()) {
                return Err(format!("{what}: {got:?}; requests {:?}", store.log()));
            }
        }
        Ok(())
    })
}

#[test]
fn the_expectation_is_the_configs() {
    if let Err(why) = check_the_expectation_is_the_configs() {
        panic!("{why}");
    }
}

// ------------------------------------------------------------- E-T7

/// `store`'s requests that write the superblock of `vol`.
fn sb_writes(store: &Recording, vol: VolumeId) -> Vec<String> {
    let at = keys::superblock(vol, 0);
    (store.writes().into_iter())
        .filter(|w| w.ends_with(&at))
        .collect()
}

/// E-T7 (the note's test 8, the engine's half): `create_volume` with a
/// key is refused before any request; `create_reserved` takes the
/// superblock its create put there, byte for byte, and refuses with
/// nothing written where there is none or another create's; it never
/// PUTs `sb/0`; and of two creates racing, the loser writes nothing.
pub(super) fn check_an_encrypted_create_takes_the_superblock_there() -> Result<()> {
    run(async {
        let k = key();
        let v = vol(0x60);
        let store = Recording::new();
        let refs = Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&k)));

        // Its own superblock, on another volume, first: the create works.
        let first = vol(0x70);
        let reserved = sealed_sb(&k, first);
        put(&store.inner, &keys::superblock(first, 0), reserved.clone()).await?;
        let got = Engine::create_reserved(
            store.clone(),
            refs.clone(),
            first,
            &reserved,
            sealed_cfg(&k),
        )
        .await
        .map(|e| e.head_commit_hash());
        if got.is_err() {
            return Err(format!("a first create on its own superblock: {got:?}"));
        }
        store.clear();

        let got = Engine::create_volume(store.clone(), refs.clone(), v, SIZE, sealed_cfg(&k))
            .await
            .map(|e| e.head_commit_hash());
        if !matches!(got, Err(EngineError::Encrypted(_))) || !store.log().is_empty() {
            return Err(format!(
                "create_volume with a key: requests {:?}; {got:?}",
                store.log()
            ));
        }

        let mine = sealed_sb(&k, v);
        store.clear();
        let got = Engine::create_reserved(store.clone(), refs.clone(), v, &mine, sealed_cfg(&k))
            .await
            .map(|e| e.head_commit_hash());
        if !matches!(got, Err(EngineError::InvalidIo(_))) || !store.writes().is_empty() {
            return Err(format!(
                "no superblock reserved: {got:?}; requests {:?}",
                store.log()
            ));
        }

        for (what, there) in [
            (
                "another key's superblock",
                sealed_sb(&key_of(0x80, 0x40, 1), v),
            ),
            ("another attempt's superblock", sealed_sb(&k, v)),
        ] {
            put(&store.inner, &keys::superblock(v, 0), there).await?;
            store.clear();
            let got =
                Engine::create_reserved(store.clone(), refs.clone(), v, &mine, sealed_cfg(&k))
                    .await
                    .map(|e| e.head_commit_hash());
            if !matches!(got, Err(EngineError::VolumeExists(_))) || !store.writes().is_empty() {
                return Err(format!("{what}: {got:?}; requests {:?}", store.log()));
            }
        }

        put(&store.inner, &keys::superblock(v, 0), mine.clone()).await?;
        store.clear();
        // The geometry is the superblock's, whatever the config says.
        let cfg = EngineConfig {
            shard_bytes: 1 << 30,
            ..sealed_cfg(&k)
        };
        let engine = named(
            "its own superblock",
            Engine::create_reserved(store.clone(), refs.clone(), v, &mine, cfg).await,
        )?;
        let head = engine.head_commit_hash();
        if (engine.size(), engine.shard_bytes()) != (SIZE, SHARD) {
            return Err(format!(
                "its own superblock: geometry {} in {}, want {SIZE} in {SHARD}",
                engine.size(),
                engine.shard_bytes()
            ));
        }
        if !sb_writes(&store, v).is_empty() {
            return Err(format!("its own superblock: requests {:?}", store.log()));
        }
        let bytes = named("its refs", store.inner.get(&refs_key(v), None).await)?;
        match SealedRefs::open(&bytes, &k, v) {
            Ok(r) if r.seq == 1 && r.rows.refs == [("head".to_string(), head, 0)] => {}
            other => return Err(format!("its own superblock: refs {other:?}")),
        }
        let reopened = Engine::open(store.clone(), refs.clone(), v, sealed_cfg(&k))
            .await
            .map(|e| e.head_commit_hash());
        if reopened.as_ref().ok() != Some(&head) {
            return Err(format!("its own superblock: reopened {reopened:?}"));
        }

        // Two creates of one name, A and B with two keys of the lineage
        // (as M4.5f's create draws), each PUTting its own superblock
        // with IfNoneMatch: one VK in `sb/0`, and the loser's engine
        // create writes nothing, whichever order the engine creates run.
        let (ka, kb) = (key_of(0x00, 0x40, 1), key_of(0x80, 0x40, 1));
        for interleaving in ["A's create first", "B's create first", "A's reply lost"] {
            let store = Recording::new();
            let fault = FaultStore::new(store.clone());
            let (sa, sb) = (sealed_sb(&ka, v), sealed_sb(&kb, v));
            let at = keys::superblock(v, 0);
            if interleaving == "A's reply lost" {
                fault.arm_after(FaultOp::Put, "/sb/0", 0).await;
            }
            let a_put = fault
                .put_if(&at, sa.clone().into(), Precondition::IfNoneMatch)
                .await;
            fault.disarm().await;
            let b_put = fault
                .put_if(&at, sb.clone().into(), Precondition::IfNoneMatch)
                .await;
            if !matches!(b_put, Err(StoreError::PreconditionFailed(_))) {
                return Err(format!("{interleaving}: B's PUT {b_put:?} (A's {a_put:?})"));
            }
            let create = |key: &Arc<LineageKey>, s: Vec<u8>| {
                let (fault, key) = (fault.clone(), Arc::clone(key));
                async move {
                    let refs = Arc::new(ObjectRefStore::sealed(fault.clone(), Arc::clone(&key)));
                    Engine::create_reserved(fault, refs, v, &s, sealed_cfg(&key))
                        .await
                        .map(|e| e.head_commit_hash())
                }
            };
            let (a_got, b_got, b_writes);
            if interleaving == "B's create first" {
                store.clear();
                b_got = create(&kb, sb.clone()).await;
                b_writes = store.writes();
                a_got = create(&ka, sa.clone()).await;
            } else {
                a_got = create(&ka, sa.clone()).await;
                store.clear();
                b_got = create(&kb, sb.clone()).await;
                b_writes = store.writes();
            }
            if a_got.is_err()
                || !matches!(b_got, Err(EngineError::VolumeExists(_)))
                || !b_writes.is_empty()
            {
                return Err(format!(
                    "{interleaving}: A {a_got:?}, B {b_got:?}, B's writes {b_writes:?}"
                ));
            }
            let there = named("sb/0", store.inner.get(&at, None).await)?;
            let under = |key: &LineageKey| {
                UnverifiedSuperblock::parse(&there)
                    .and_then(|u| u.verify(key, v, None))
                    .is_ok()
            };
            if !under(&ka) || under(&kb) {
                return Err(format!("{interleaving}: sb/0 is not A's alone"));
            }
        }
        Ok(())
    })
}

#[test]
fn an_encrypted_create_takes_the_superblock_there() {
    if let Err(why) = check_an_encrypted_create_takes_the_superblock_there() {
        panic!("{why}");
    }
}

// ------------------------------------------------------------- E-T8

/// E-T8 (the note's test 12): a sealed chain is of one lineage and key,
/// encrypted throughout, every base's superblock there; a plain chain
/// reads no base's superblock, and refuses an encrypted source at its
/// superblock (Q6).
pub(super) fn check_a_chain_is_one_lineage_all_plain_or_all_encrypted() -> Result<()> {
    run(async {
        let k = key();
        let store = Recording::new();
        let refs = Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&k)));
        let plain_refs = Arc::new(ObjectRefStore::new(store.clone()));

        // A sealed chain of one lineage and key opens.
        let (a, c) = (vol(0x30), vol(0x50));
        let (a_head, index) = make_root(&store.inner, &refs, a, sealed_sb(&k, a)).await?;
        let head = make_clone(
            &store.inner,
            &refs,
            c,
            sealed_sb(&k, c),
            sealed_base(&k, c, a, a_head),
            index,
        )
        .await?;
        for call in OPENS {
            let got = attempt(call, store.clone(), refs.clone(), c, head, sealed_cfg(&k)).await;
            if got.as_ref().ok() != Some(&head) {
                return Err(format!("a sealed chain of one lineage: {call:?}: {got:?}"));
            }
        }

        // Sealed chains: each clone is k's, its base is not.
        let other_vk = key_of(0x80, 0x40, 1);
        let theirs = Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&other_vk)));
        let cases: [(&str, VolumeId, VolumeId); 3] = [
            ("a base of another VK", vol(0x60), vol(0x70)),
            (
                "a plain base under an encrypted clone",
                vol(0x80),
                vol(0x90),
            ),
            ("a base whose sb/0 is gone", vol(0xa0), vol(0xb0)),
        ];
        for (n, (what, base, clone)) in cases.into_iter().enumerate() {
            let (base_head, index) = match n {
                0 => make_root(&store.inner, &theirs, base, sealed_sb(&other_vk, base)).await?,
                1 => make_root(&store.inner, &plain_refs, base, plain_sb(base)).await?,
                _ => make_root(&store.inner, &refs, base, sealed_sb(&k, base)).await?,
            };
            let head = make_clone(
                &store.inner,
                &refs,
                clone,
                sealed_sb(&k, clone),
                sealed_base(&k, clone, base, base_head),
                index,
            )
            .await?;
            if n == 2 {
                named(
                    "the base's sb/0",
                    store.inner.delete(&keys::superblock(base, 0)).await,
                )?;
            }
            for call in OPENS {
                let got = attempt(
                    call,
                    store.clone(),
                    refs.clone(),
                    clone,
                    head,
                    sealed_cfg(&k),
                )
                .await;
                if got.is_ok() {
                    return Err(format!("{what}: {call:?}: opened"));
                }
            }
        }

        // Plain chains. A plain clone of an encrypted source is refused
        // at the source's superblock, nothing written.
        let s = vol(0xc0);
        let (s_head, _) = make_root(&store.inner, &refs, s, sealed_sb(&k, s)).await?;
        for unconditional in [true, false] {
            store.clear();
            let (dst, cfg) = (vol(0xd0), EngineConfig::default());
            let got = if unconditional {
                Engine::clone_volume(store.clone(), plain_refs.clone(), dst, SIZE, s, s_head, cfg)
                    .await
            } else {
                Engine::clone_volume_new(
                    store.clone(),
                    plain_refs.clone(),
                    dst,
                    SIZE,
                    s,
                    s_head,
                    cfg,
                )
                .await
            }
            .map(|e| e.head_commit_hash());
            if !matches!(
                got,
                Err(EngineError::Format(FormatError::SealedWherePlain { .. }))
            ) || store.log() != [get_sb(s)]
            {
                return Err(format!(
                    "a plain clone of an encrypted source (unconditional {unconditional}): {got:?}; requests {:?}",
                    store.log()
                ));
            }
        }

        // A plain chain opens as before, with the same requests, also
        // when its base's sb/0 is gone.
        let (a, b) = (vol(0x10), vol(0x20));
        let memory = skynbd_refs::MemoryRefStore::new();
        let cfg = || EngineConfig {
            shard_bytes: SHARD,
            ..EngineConfig::default()
        };
        let base = named(
            "a plain base",
            Engine::create_volume(store.clone(), memory.clone(), a, SIZE, cfg()).await,
        )?;
        let base_head = base.head_commit_hash();
        named(
            "a plain clone",
            Engine::clone_volume_new(store.clone(), memory.clone(), b, SIZE, a, base_head, cfg())
                .await,
        )?;
        let mut seen = Vec::new();
        for gone in [false, true] {
            if gone {
                named(
                    "the base's sb/0",
                    store.inner.delete(&keys::superblock(a, 0)).await,
                )?;
            }
            store.clear();
            let got = Engine::open(store.clone(), memory.clone(), b, cfg()).await;
            if let Err(e) = got {
                return Err(format!("a plain chain (base sb/0 gone {gone}): {e:?}"));
            }
            seen.push(store.log());
        }
        if seen[0] != seen[1] || seen[0].contains(&get_sb(a)) {
            return Err(format!("a plain chain: requests {seen:?}"));
        }
        Ok(())
    })
}

#[test]
fn a_chain_is_one_lineage_all_plain_or_all_encrypted() {
    if let Err(why) = check_a_chain_is_one_lineage_all_plain_or_all_encrypted() {
        panic!("{why}");
    }
}

// ------------------------------------------------------------- E-T9

/// Head with its parent, every other ref alone.
struct Refs;

impl RootPolicy for Refs {
    fn roots(&self, _: VolumeId, rows: &skynbd_refs::Rows, _: u64) -> RootSet {
        let mut set = RootSet::default();
        for (name, value) in &rows.refs {
            if name == "head" {
                set.with_parent.push(value.commit);
            } else {
                set.commits.push(value.commit);
            }
        }
        set
    }
}

/// E-T9: `fsck`, `commit_extents`, `sweep_volume` and `fsck_exact` take
/// the expectation (Q7): on an encrypted clone they work with the key and
/// are refused plain; given a refs store whose expectation differs, each
/// that takes one is refused before any request.
pub(super) fn check_the_free_functions_take_the_expectation() -> Result<()> {
    run(async {
        let k = key();
        let store = Recording::new();
        let sealed = Arc::new(ObjectRefStore::sealed(store.clone(), Arc::clone(&k)));
        let plain_refs = Arc::new(ObjectRefStore::new(store.clone()));
        let (a, c) = (vol(0x60), vol(0x70));
        let (a_head, index) = make_root(&store.inner, &sealed, a, sealed_sb(&k, a)).await?;
        let c_head = make_clone(
            &store.inner,
            &sealed,
            c,
            sealed_sb(&k, c),
            sealed_base(&k, c, a, a_head),
            index,
        )
        .await?;
        let (with, plain) = (Encryption::Sealed(Arc::clone(&k)), Encryption::Plain);
        let params = SweepParams::default();

        // With the key.
        match fsck(&store, &sealed, c, &with).await {
            Ok(r) if !r.refs.is_empty() && r.refs.iter().all(|(_, e)| e.is_none()) => {}
            other => return Err(format!("fsck with the key: {other:?}")),
        }
        match commit_extents(&store, c, &with, &c_head).await {
            Ok(_) => {}
            other => return Err(format!("commit_extents with the key: {other:?}")),
        }
        match sweep_volume(&store, &sealed, c, &with, &Refs, &params, &Open).await {
            Ok(r) if r.ended == Some(SweepEnd::Done) => {}
            other => return Err(format!("sweep_volume with the key: {other:?}")),
        }
        match fsck_exact(&store, &sealed, c, &with, &Refs).await {
            Ok(r) if r.refused.is_none() => {}
            other => return Err(format!("fsck_exact with the key: {other:?}")),
        }

        // Plain, over a plain refs store: the sealed base refuses.
        let sealed_where_plain = |e: &EngineError| {
            matches!(e, EngineError::Format(FormatError::SealedWherePlain { .. }))
        };
        let got = fsck(&store, &plain_refs, c, &plain).await.err();
        if !got.as_ref().is_some_and(sealed_where_plain) {
            return Err(format!("fsck plain: {got:?}"));
        }
        let got = commit_extents(&store, c, &plain, &c_head).await.err();
        if !got.as_ref().is_some_and(sealed_where_plain) {
            return Err(format!("commit_extents plain: {got:?}"));
        }
        let got = sweep_volume(&store, &plain_refs, c, &plain, &Refs, &params, &Open)
            .await
            .err();
        if !got.as_ref().is_some_and(sealed_where_plain) {
            return Err(format!("sweep_volume plain: {got:?}"));
        }
        let got = fsck_exact(&store, &plain_refs, c, &plain, &Refs)
            .await
            .err();
        if !got.as_ref().is_some_and(sealed_where_plain) {
            return Err(format!("fsck_exact plain: {got:?}"));
        }

        // A refs store of the other expectation: no request.
        for (what, enc, refs) in [
            (
                "a sealed expectation over a plain refs store",
                &with,
                &plain_refs,
            ),
            (
                "a plain expectation over a sealed refs store",
                &plain,
                &sealed,
            ),
        ] {
            let differs = |e: Option<EngineError>, seen: Vec<String>| match e {
                Some(EngineError::RefsExpectation { .. }) if seen.is_empty() => Ok(()),
                other => Err(format!("{other:?}; requests {seen:?}")),
            };
            store.clear();
            let got = fsck(&store, refs, c, enc).await.err();
            differs(got, store.log()).map_err(|e| format!("{what}: fsck: {e}"))?;
            store.clear();
            let got = sweep_volume(&store, refs, c, enc, &Refs, &params, &Open)
                .await
                .err();
            differs(got, store.log()).map_err(|e| format!("{what}: sweep_volume: {e}"))?;
            store.clear();
            let got = fsck_exact(&store, refs, c, enc, &Refs).await.err();
            differs(got, store.log()).map_err(|e| format!("{what}: fsck_exact: {e}"))?;
        }
        Ok(())
    })
}

#[test]
fn the_free_functions_take_the_expectation() {
    if let Err(why) = check_the_free_functions_take_the_expectation() {
        panic!("{why}");
    }
}
