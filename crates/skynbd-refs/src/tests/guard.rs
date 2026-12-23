//! The guard of a sealed refs store and the view of one version (M4.5f
//! step f4, the daemon plan's §1.11.2): what `refs.mark` stands on.
//!
//! - `version_view` reads one version with one GET: its `seq`, its body's
//!   digest (the same as `version`'s) and its rows.
//! - Every write of a guarded store (a transaction, a CAS, the lease's
//!   take, renewal and release) passes `admit` once, after its version
//!   was read and opened and before its PUT, with that version and the
//!   rows the write makes; and `landed` once its PUT has landed, with the
//!   version written, whose digest is the one a later read gives.
//! - A refusal sends nothing: the object is as it was, and the caller is
//!   told `RefError::Refused`.
//! - No `admit` on a store error, nor on an object that fails its tag.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use skynbd_format::{Codec, RefsObject};
use skynbd_store::{FaultOp, FaultStore, MemoryStore, ObjectStore};
use skynbd_types::VolumeId;
use skyzfs_crypt::{FrameSize, KeyId, LineageKey, Suite, VolumeKey};

use crate::{
    refs_key, Admitted, ObjectRefStore, RefError, RefOp, RefStore, RefsGuard, RefsRows, Refused,
    TxnOutcome, VersionView,
};

fn vol() -> VolumeId {
    VolumeId(ulid::Ulid::from_bytes(core::array::from_fn(|i| {
        0x60 + i as u8
    })))
}

fn key() -> Arc<LineageKey> {
    Arc::new(LineageKey::new(
        VolumeKey::from_bytes(&core::array::from_fn(|i| i as u8)),
        core::array::from_fn(|i| 0x40 + i as u8),
        KeyId(1),
        Suite::One,
        FrameSize::K64,
    ))
}

fn run<F: Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a current-thread runtime")
        .block_on(f)
}

/// What a [`Recorder`] was told, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Told {
    Admit {
        read: VersionView,
        since: u64,
        after: RefsRows,
    },
    Landed(VersionView),
}

/// A guard that records what it is told and refuses while `refuse`; it
/// answers [`Admitted::Moved`] `moved` times first. Where it stands before
/// a read is the count of reads begun before it.
#[derive(Default)]
struct Recorder {
    told: Mutex<Vec<Told>>,
    refuse: Mutex<bool>,
    moved: Mutex<u32>,
    reads: Mutex<u64>,
}

impl Recorder {
    fn told(&self) -> Vec<Told> {
        self.told.lock().expect("the record").clone()
    }

    fn clear(&self) {
        self.told.lock().expect("the record").clear();
    }
}

impl RefsGuard for Recorder {
    fn before_read(&self, _: VolumeId) -> u64 {
        let mut reads = self.reads.lock().expect("the reads");
        *reads += 1;
        *reads - 1
    }

    fn admit(
        &self,
        _: VolumeId,
        read: &VersionView,
        since: u64,
        after: &RefsRows,
    ) -> Result<Admitted, Refused> {
        self.told.lock().expect("the record").push(Told::Admit {
            read: read.clone(),
            since,
            after: after.clone(),
        });
        if *self.refuse.lock().expect("the switch") {
            return Err(Refused("the recorder refuses".into()));
        }
        let mut moved = self.moved.lock().expect("the moves");
        if *moved > 0 {
            *moved -= 1;
            return Ok(Admitted::Moved);
        }
        Ok(Admitted::Yes)
    }

    fn landed(&self, _: VolumeId, written: &VersionView) {
        self.told
            .lock()
            .expect("the record")
            .push(Told::Landed(written.clone()));
    }
}

fn cas(name: &str, from: Option<crate::RefValue>, to: u8) -> RefOp {
    RefOp::CasRef {
        name: name.into(),
        expected: from,
        new_commit: Some([to; 32]),
    }
}

/// The guard is told of each write: `admit` with the version read and the
/// rows after, then `landed` with the version written.
fn check_every_write_is_admitted_and_landed() -> Result<(), String> {
    run(async {
        let bucket = MemoryStore::new();
        let plain_writer = ObjectRefStore::sealed(bucket.clone(), key());
        plain_writer
            .transact(vol(), vec![cas("head", None, 1)])
            .await
            .map_err(|e| e.to_string())?;
        let recorder = Arc::new(Recorder::default());
        let guarded =
            ObjectRefStore::sealed(bucket.clone(), key()).with_guard(Arc::clone(&recorder) as _);
        let before = guarded
            .version_view(vol())
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no version")?;
        let digest = guarded
            .version(vol())
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no version")?;
        if (before.seq, before.digest) != (digest.seq, digest.digest) {
            return Err(format!(
                "the view's seq and digest {:?} are not version()'s {digest:?}",
                (before.seq, before.digest)
            ));
        }
        if before.rows.head() != Some([1; 32]) || before.seq != 1 {
            return Err(format!("the view {before:?}"));
        }
        let head = before.rows.refs.get("head").copied();
        let out = guarded
            .transact(
                vol(),
                vec![
                    cas("head", head, 2),
                    RefOp::MetaPut {
                        key: "skyzfs/snap/t".into(),
                        value: b"row".to_vec(),
                    },
                ],
            )
            .await
            .map_err(|e| e.to_string())?;
        if out != TxnOutcome::Committed {
            return Err(format!("the transaction: {out:?}"));
        }
        let told = recorder.told();
        let [Told::Admit {
            read,
            since: 0,
            after,
        }, Told::Landed(written)] = told.as_slice()
        else {
            return Err(format!("told {told:?}"));
        };
        if read != &before {
            return Err(format!("admit read {read:?}, not {before:?}"));
        }
        if after.head() != Some([2; 32])
            || after.meta.get("skyzfs/snap/t").map(Vec::as_slice) != Some(&b"row"[..])
        {
            return Err(format!("admit's rows after {after:?}"));
        }
        let now = guarded
            .version_view(vol())
            .await
            .map_err(|e| e.to_string())?
            .ok_or("no version")?;
        if written != &now || now.seq != 2 {
            return Err(format!("landed {written:?}, and a read gives {now:?}"));
        }
        // The lease's take and renewal, and a pin, pass it too.
        recorder.clear();
        guarded
            .lease_acquire(vol(), "a", 30_000)
            .await
            .map_err(|e| e.to_string())?;
        guarded
            .lease_renew(vol(), "a", 1, 30_000)
            .await
            .map_err(|e| e.to_string())?;
        guarded
            .transact(
                vol(),
                vec![RefOp::Pin {
                    name: "head".into(),
                    holder: "reader".into(),
                }],
            )
            .await
            .map_err(|e| e.to_string())?;
        let told = recorder.told();
        let admits = told
            .iter()
            .filter(|t| matches!(t, Told::Admit { .. }))
            .count();
        let landed = told.iter().filter(|t| matches!(t, Told::Landed(_))).count();
        if (admits, landed) != (3, 3) {
            return Err(format!(
                "{admits} admits and {landed} landed for three writes"
            ));
        }
        let seqs: Vec<u64> = told
            .iter()
            .filter_map(|t| match t {
                Told::Landed(v) => Some(v.seq),
                _ => None,
            })
            .collect();
        if seqs != [3, 4, 5] {
            return Err(format!("landed at seq {seqs:?}"));
        }
        if let Some(Told::Landed(last)) = told.last() {
            if last.rows.pins.get("head") != Some(&BTreeSet::from(["reader".to_string()])) {
                return Err(format!("the pin is not in what landed: {last:?}"));
            }
        }
        Ok(())
    })
}

/// A refusal sends nothing, and says `Refused`.
fn check_a_refusal_sends_nothing() -> Result<(), String> {
    run(async {
        let bucket = MemoryStore::new();
        ObjectRefStore::sealed(bucket.clone(), key())
            .transact(vol(), vec![cas("head", None, 1)])
            .await
            .map_err(|e| e.to_string())?;
        let held = bucket
            .get(&refs_key(vol()), None)
            .await
            .map_err(|e| e.to_string())?;
        let recorder = Arc::new(Recorder::default());
        *recorder.refuse.lock().expect("the switch") = true;
        let guarded =
            ObjectRefStore::sealed(bucket.clone(), key()).with_guard(Arc::clone(&recorder) as _);
        let head = guarded
            .get(vol(), "head")
            .await
            .map_err(|e| e.to_string())?;
        match guarded.transact(vol(), vec![cas("head", head, 2)]).await {
            Err(RefError::Refused(why)) if why.contains("the recorder refuses") => {}
            other => return Err(format!("a refused write gave {other:?}")),
        }
        match guarded.lease_acquire(vol(), "a", 30_000).await {
            Err(RefError::Refused(_)) => {}
            other => return Err(format!("a refused take gave {other:?}")),
        }
        let now = bucket
            .get(&refs_key(vol()), None)
            .await
            .map_err(|e| e.to_string())?;
        if now != held {
            return Err("a refused write changed the object".into());
        }
        if recorder.told().iter().any(|t| matches!(t, Told::Landed(_))) {
            return Err("landed told of a refused write".into());
        }
        Ok(())
    })
}

/// A write its guard finds moved (B1) is not sent: it is read again,
/// with where the guard stands taken again before the read, and sent once
/// admitted.
fn check_a_moved_write_is_read_again() -> Result<(), String> {
    run(async {
        let bucket = MemoryStore::new();
        ObjectRefStore::sealed(bucket.clone(), key())
            .transact(vol(), vec![cas("head", None, 1)])
            .await
            .map_err(|e| e.to_string())?;
        let recorder = Arc::new(Recorder::default());
        *recorder.moved.lock().expect("the moves") = 2;
        let guarded =
            ObjectRefStore::sealed(bucket.clone(), key()).with_guard(Arc::clone(&recorder) as _);
        let head = Some(crate::RefValue {
            commit: [1; 32],
            generation: 0,
        });
        let out = guarded
            .transact(vol(), vec![cas("head", head, 2)])
            .await
            .map_err(|e| e.to_string())?;
        if out != TxnOutcome::Committed {
            return Err(format!("a moved write gave {out:?}"));
        }
        let told = recorder.told();
        let sinces: Vec<u64> = told
            .iter()
            .filter_map(|t| match t {
                Told::Admit { since, read, .. } if read.seq == 1 => Some(*since),
                _ => None,
            })
            .collect();
        let landed: Vec<u64> = told
            .iter()
            .filter_map(|t| match t {
                Told::Landed(v) => Some(v.seq),
                _ => None,
            })
            .collect();
        if sinces != [0, 1, 2] || landed != [2] {
            return Err(format!(
                "admits of seq 1 since {sinces:?}, landed at {landed:?}: told {told:?}"
            ));
        }
        Ok(())
    })
}

/// No `admit` on a store error, nor on an object that fails its tag.
fn check_no_admit_without_an_authentic_version() -> Result<(), String> {
    run(async {
        let bucket = FaultStore::new(MemoryStore::new());
        ObjectRefStore::sealed(bucket.clone(), key())
            .transact(vol(), vec![cas("head", None, 1)])
            .await
            .map_err(|e| e.to_string())?;
        let recorder = Arc::new(Recorder::default());
        let guarded =
            ObjectRefStore::sealed(bucket.clone(), key()).with_guard(Arc::clone(&recorder) as _);
        bucket.arm(FaultOp::Any, "refs", 0).await;
        let head = Some(crate::RefValue {
            commit: [1; 32],
            generation: 0,
        });
        match guarded.transact(vol(), vec![cas("head", head, 2)]).await {
            Err(RefError::Backend(_)) => {}
            other => return Err(format!("a store error gave {other:?}")),
        }
        bucket.disarm().await;
        // A plain object where a sealed one is expected: refused.
        let plain = RefsObject::default().encode().map_err(|e| e.to_string())?;
        bucket
            .put(&refs_key(vol()), Bytes::from(plain))
            .await
            .map_err(|e| e.to_string())?;
        match guarded.transact(vol(), vec![cas("head", head, 2)]).await {
            Err(RefError::Format(_)) => {}
            other => return Err(format!("a plain object gave {other:?}")),
        }
        match guarded.version_view(vol()).await {
            Err(RefError::Format(_)) => {}
            other => return Err(format!("version_view of a plain object gave {other:?}")),
        }
        if !recorder.told().is_empty() {
            return Err(format!("told {:?}", recorder.told()));
        }
        Ok(())
    })
}

/// No refs object: nothing was read to judge, so the guard is not asked
/// (it would record a verdict on no version) and the write is refused:
/// a guarded store never makes a refs object anew.
fn check_no_object_is_refused_unasked() -> Result<(), String> {
    run(async {
        let bucket = MemoryStore::new();
        let recorder = Arc::new(Recorder::default());
        let guarded =
            ObjectRefStore::sealed(bucket.clone(), key()).with_guard(Arc::clone(&recorder) as _);
        match guarded.transact(vol(), vec![cas("head", None, 1)]).await {
            Err(RefError::Refused(why)) if why.contains("no refs object") => {}
            other => return Err(format!("a write with no refs object gave {other:?}")),
        }
        match guarded.lease_acquire(vol(), "a", 30_000).await {
            Err(RefError::Refused(_)) => {}
            other => return Err(format!("a take with no refs object gave {other:?}")),
        }
        if bucket
            .exists(&refs_key(vol()))
            .await
            .map_err(|e| e.to_string())?
        {
            return Err("a guarded store made a refs object anew".into());
        }
        if !recorder.told().is_empty() {
            return Err(format!("told {:?}", recorder.told()));
        }
        Ok(())
    })
}

#[test]
fn a_guarded_store_tells_its_guard_of_every_write() {
    check_every_write_is_admitted_and_landed().expect("admitted and landed");
    check_a_refusal_sends_nothing().expect("nothing sent");
    check_no_admit_without_an_authentic_version().expect("no admit");
    check_a_moved_write_is_read_again().expect("read again");
}

#[test]
fn a_guarded_store_writes_no_refs_object_anew() {
    check_no_object_is_refused_unasked().expect("refused, the guard not asked");
}

/// `version_view` of no object is `None`.
#[test]
fn a_view_of_no_object_is_none() {
    run(async {
        let store = ObjectRefStore::sealed(MemoryStore::new(), key());
        assert_eq!(store.version_view(vol()).await.expect("a read"), None);
    });
}
