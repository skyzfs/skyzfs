//! The store as it is, for the sweep's courses (M4.4 test tooling, D1 of
//! `docs/skyzfs-sweep-courses-plan.md`, B2 and B3): `objects`, `fsck`,
//! `fsck --exact` and `rows --prefix P`. Each reads; none writes.
//!
//! - `objects`: every key under the volume's prefix, sorted, one line
//!   each, `obj<TAB>KEY<TAB>SIZE<TAB>MTIME_MS` from the store's listing
//!   (`ObjectStore::list_sized`: S3's `Size` and `LastModified`); `-` for
//!   a figure the store did not give. Exit 0, or 2.
//! - `fsck`: every ref's closure (`maintenance::fsck`), which stops at
//!   the first object a ref's walk cannot read: `missing<TAB>KEY` for each
//!   object a walk found not there (one per ref at most; the same key
//!   once), `bad<TAB>REF<TAB>WHY` for a ref whose walk failed on anything
//!   else (an object that does not decode or hash to its name, an emap
//!   that disagrees with the tree), then `fsck<TAB>clean`, or
//!   `fsck<TAB>missing<TAB>N<TAB>bad<TAB>M`. A store that does not answer
//!   is the command's own error.
//! - `fsck --exact`: `fsck_exact` under SkyZFS's roots (`gc::Roots`,
//!   with no in-process roots: no known window, no publish, no fetcher's
//!   base; a reader pin counts until its expiry at the refs object's
//!   time, with no margin): `missing<TAB>KEY` for each object a root
//!   reaches that is not there, and for what a commit left in the store
//!   misses (a commit that cannot be read is `missing<TAB>KEY: WHY`),
//!   `extra<TAB>KEY` for each key under the prefix that nothing reaches
//!   and that is not a fixed key (`refs`, `base`, `sb/`), or
//!   `refused<TAB>WHY` where the check could not be made (a row that
//!   does not read); then `fsck<TAB>clean`,
//!   `fsck<TAB>missing<TAB>N<TAB>extra<TAB>M`, or `fsck<TAB>refused`.
//! - `rows --prefix P`: the meta rows of the refs object whose key
//!   begins with P, in the object's order, as `decode-refs` prints them,
//!   `meta<TAB>KEY<TAB>LEN<TAB>BLAKE3`, from one GET of the object. Exit
//!   0, or 2 (no refs object, or one that does not decode).
//!
//! `fsck` exits 0 clean, 1 for any line before the last, and 2 for its
//! own error: a store that does not answer, also where `fsck_exact`
//! words it as its mark given up (`refused` naming a backend error). A
//! tab or a line break in a reason is printed as a space.

use std::collections::BTreeSet;

use skynbd_refs::{refs_key, RefStore};
use skynbd_store::{Listed, ObjectStore};
use skynbd_types::VolumeId;

use crate::keyed::{Failure, Volume};

/// What a command prints on stdout, and its exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Said {
    pub lines: Vec<String>,
    pub code: u8,
}

/// The line of `objects` for one key.
pub(crate) fn object_line(l: &Listed) -> String {
    let figure = |v: Option<u64>| v.map_or_else(|| "-".to_string(), |v| v.to_string());
    format!("obj\t{}\t{}\t{}", l.key, figure(l.size), figure(l.mtime))
}

/// `objects`' lines for the volume `vol`.
pub(crate) async fn objects_on<S: ObjectStore>(
    store: &S,
    vol: VolumeId,
) -> Result<Vec<String>, String> {
    let prefix = skynbd_engine::keys::volume_prefix(vol);
    let mut listed = store
        .list_sized(&prefix)
        .await
        .map_err(|e| format!("list {prefix}: {e}"))?;
    listed.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(listed.iter().map(object_line).collect())
}

/// A reason on one field of a line: tabs and line breaks as spaces.
fn one_field(why: &str) -> String {
    why.replace(['\t', '\n', '\r'], " ")
}

/// How a ref's walk ended in `maintenance::fsck`, by the words of the
/// engine's error (`EngineError`'s and `StoreError`'s `Display`, pinned
/// by this module's tests): an object not there (its key), a store that
/// did not answer (the command's own error), or anything else.
enum Walk<'a> {
    Missing(&'a str),
    NoAnswer,
    Bad,
}

fn walk_of(why: &str) -> Walk<'_> {
    if let Some(key) = why
        .strip_prefix("store: object not found: ")
        .or_else(|| why.strip_prefix("corrupt volume state: missing data object "))
    {
        return Walk::Missing(key);
    }
    if is_no_answer(why) {
        return Walk::NoAnswer;
    }
    Walk::Bad
}

/// Whether `why` is a store that did not answer (`StoreError::Backend`),
/// as the engine words it, alone or wrapped.
fn is_no_answer(why: &str) -> bool {
    why.starts_with("backend error: ") || why.contains("store: backend error: ")
}

/// `fsck`'s lines and exit code for the volume `vol`, with its key
/// where it is encrypted (M4.5f step f8).
pub(crate) async fn fsck_on<S: ObjectStore, R: RefStore>(
    store: &S,
    refs: &R,
    vol: &Volume,
) -> Result<Said, String> {
    let report = skynbd_engine::maintenance::fsck(store, refs, vol.id, &vol.encryption())
        .await
        .map_err(|e| format!("fsck: {e}"))?;
    let mut missing = BTreeSet::new();
    let mut bad = Vec::new();
    for (name, why) in &report.refs {
        let Some(why) = why else {
            continue;
        };
        match walk_of(why) {
            Walk::Missing(key) => {
                missing.insert(key.to_string());
            }
            Walk::NoAnswer => return Err(format!("fsck of {name}: {why}")),
            Walk::Bad => bad.push(format!("bad\t{name}\t{}", one_field(why))),
        }
    }
    let (n, m) = (missing.len(), bad.len());
    let mut lines: Vec<String> = missing
        .into_iter()
        .map(|k| format!("missing\t{k}"))
        .collect();
    lines.extend(bad);
    let code = if lines.is_empty() {
        lines.push("fsck\tclean".into());
        0
    } else {
        lines.push(format!("fsck\tmissing\t{n}\tbad\t{m}"));
        1
    };
    Ok(Said { lines, code })
}

/// `fsck --exact`'s lines and exit code for the volume `vol`, under
/// SkyZFS's roots with none of an uploader's own, with the volume's key
/// where it is encrypted (M4.5f step f8; the sweep over an encrypted
/// volume is M4.5g's).
pub(crate) async fn fsck_exact_on<S: ObjectStore, R: RefStore>(
    store: &S,
    refs: &R,
    vol: &Volume,
) -> Result<Said, String> {
    let roots = skyzfs_upload::gc::Roots::default();
    let report = skynbd_engine::sweep::fsck_exact(store, refs, vol.id, &vol.encryption(), &roots)
        .await
        .map_err(|e| format!("fsck --exact: {e}"))?;
    if let Some(why) = &report.refused {
        // The mark gives up on a store that does not answer, and
        // `fsck_exact` says so as a refusal: that is not a finding.
        if is_no_answer(why) {
            return Err(format!("fsck --exact: {why}"));
        }
        return Ok(Said {
            lines: vec![
                format!("refused\t{}", one_field(why)),
                "fsck\trefused".into(),
            ],
            code: 1,
        });
    }
    let mut lines: Vec<String> = report
        .missing
        .iter()
        .map(|k| format!("missing\t{}", one_field(k)))
        .collect();
    lines.extend(report.extra.iter().map(|k| format!("extra\t{k}")));
    let code = if lines.is_empty() {
        lines.push("fsck\tclean".into());
        0
    } else {
        lines.push(format!(
            "fsck\tmissing\t{}\textra\t{}",
            report.missing.len(),
            report.extra.len()
        ));
        1
    };
    Ok(Said { lines, code })
}

/// The line of a meta row, as `decode-refs` and `rows` print it.
pub(crate) fn meta_line(key: &str, value: &[u8]) -> String {
    format!(
        "meta\t{key}\t{}\t{}",
        value.len(),
        blake3::hash(value).to_hex()
    )
}

/// `rows`' lines: the meta rows of the refs object `body` of `vol` under
/// `prefix`: an SREF v2 opened under the volume's key where it is
/// encrypted (M4.5f step f8), an SREF v1 where it is plain.
pub(crate) fn rows_lines(body: &[u8], vol: &Volume, prefix: &str) -> Result<Vec<String>, String> {
    use skynbd_format::{Codec, FormatError, RefsObject, SealedRefs};
    let o = match &vol.key {
        None => RefsObject::decode(body).map_err(|e| match e {
            FormatError::SealedWherePlain { .. } => crate::keyed::ENCRYPTED_WORDS.to_string(),
            e => format!("not a refs object: {e}"),
        })?,
        Some(key) => {
            SealedRefs::open(body, key, vol.id)
                .map_err(|e| format!("not a refs object of the volume under its key: {e}"))?
                .rows
        }
    };
    Ok(o.meta
        .iter()
        .filter(|(key, _)| key.starts_with(prefix))
        .map(|(key, value)| meta_line(key, value))
        .collect())
}

/// `rows`' lines for the volume `vol`, from one GET of its refs object.
pub(crate) async fn rows_on<S: ObjectStore>(
    store: &S,
    vol: &Volume,
    prefix: &str,
) -> Result<Vec<String>, String> {
    let key = refs_key(vol.id);
    let body = store
        .get(&key, None)
        .await
        .map_err(|e| format!("{key}: {e}"))?;
    rows_lines(&body, vol, prefix).map_err(|e| format!("{key}: {e}"))
}

/// `objects`.
pub(crate) async fn objects(a: &crate::Args) -> Result<u8, Failure> {
    let crate::Opened { store, vol, .. } = crate::open(a).await?;
    for line in objects_on(&store, vol.id).await? {
        println!("{line}");
    }
    Ok(0)
}

/// `fsck` and `fsck --exact`.
pub(crate) async fn fsck(a: &crate::Args) -> Result<u8, Failure> {
    let crate::Opened { store, refs, vol } = crate::open(a).await?;
    let said = if a.exact {
        fsck_exact_on(&store, refs.as_ref(), &vol).await?
    } else {
        fsck_on(&store, refs.as_ref(), &vol).await?
    };
    for line in said.lines {
        println!("{line}");
    }
    Ok(said.code)
}

/// `rows --prefix P`.
pub(crate) async fn rows(a: &crate::Args) -> Result<u8, Failure> {
    let crate::Opened { store, vol, .. } = crate::open(a).await?;
    let prefix = a.prefix.as_deref().unwrap_or("");
    for line in rows_on(&store, &vol, prefix).await? {
        println!("{line}");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use skynbd_refs::{ObjectRefStore, RefOp};
    use skynbd_store::{FaultOp, FaultStore, MemoryStore};
    use skyzfs_upload::gc::{reader_key, ReaderRow};

    type Refs = Arc<ObjectRefStore<MemoryStore>>;

    /// A volume of 1 MiB put by the stand-in (`snap/t` and head), with
    /// no emap, in a store that also holds another volume's objects.
    async fn volume(name: &str) -> (MemoryStore, Refs, VolumeId) {
        let dir =
            std::env::temp_dir().join(format!("skyzfs-nodeb-audit-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let image = dir.join("in.img");
        std::fs::write(&image, vec![7u8; 1 << 20]).expect("write image");
        let store = MemoryStore::new();
        let refs = Arc::new(ObjectRefStore::new(store.clone()));
        for vol in [crate::volume_id(name), crate::volume_id("another")] {
            crate::put_image(
                store.clone(),
                Arc::clone(&refs),
                vol,
                image.to_str().expect("path"),
                &[],
                "t",
            )
            .await
            .expect("put");
        }
        let _ = std::fs::remove_dir_all(&dir);
        // The stand-in writes an emap at its snapshot; the daemon never
        // does (M4.5b), no sweep deletes one, and `fsck --exact` counts
        // it extra: taken away, the volume is as a daemon's would be.
        for k in store.list("").await.expect("list") {
            if k.contains("/emap/") {
                store.delete(&k).await.expect("delete");
            }
        }
        (store, refs, crate::volume_id(name))
    }

    async fn keys_of(store: &MemoryStore, vol: VolumeId, part: &str) -> Vec<String> {
        store
            .list(&skynbd_engine::keys::volume_prefix(vol))
            .await
            .expect("list")
            .into_iter()
            .filter(|k| k.contains(part))
            .collect()
    }

    /// The refs object written again a few milliseconds of the store's
    /// clock after every object: nothing is young to a sweep.
    async fn touched(refs: &Refs, vol: VolumeId) {
        std::thread::sleep(std::time::Duration::from_millis(5));
        refs.transact(
            vol,
            vec![RefOp::MetaPut {
                key: "test/touched".into(),
                value: vec![1],
            }],
        )
        .await
        .expect("touched");
    }

    /// The volume swept to its roots (`gc::Roots`, no age margin), as a
    /// daemon's sweep at rest leaves it.
    async fn swept(store: &MemoryStore, refs: &Refs, vol: VolumeId) {
        touched(refs, vol).await;
        let report = skynbd_engine::sweep::sweep_volume(
            store,
            refs.as_ref(),
            vol,
            &skynbd_engine::Encryption::Plain,
            &skyzfs_upload::gc::Roots::default(),
            &skynbd_engine::sweep::SweepParams {
                age_margin_ms: 0,
                ..Default::default()
            },
            &skynbd_engine::sweep::Open,
        )
        .await
        .expect("the sweep");
        assert_eq!(
            report.ended,
            Some(skynbd_engine::sweep::SweepEnd::Done),
            "{report:?}"
        );
    }

    /// `objects` lists every key under the volume's prefix and none of
    /// another volume's, sorted, each with the size and the time the
    /// store gives; a figure the store does not give is `-`.
    /// Mutants: the whole bucket listed; size and time swapped; a key
    /// left out; no `-` for a figure not given.
    #[tokio::test]
    async fn objects_lists_the_volumes_keys_with_size_and_time() {
        let (store, _, vol) = volume("objects").await;
        let listed = store
            .list_sized(&skynbd_engine::keys::volume_prefix(vol))
            .await
            .expect("listed");
        assert!(listed.len() > 3, "{listed:?}");
        let want: Vec<String> = listed
            .iter()
            .map(|l| {
                format!(
                    "obj\t{}\t{}\t{}",
                    l.key,
                    l.size.expect("a memory store's size"),
                    l.mtime.expect("a memory store's time")
                )
            })
            .collect();
        let got = objects_on(&store, vol).await.expect("objects");
        assert_eq!(got, want);
        let mut sorted = got.clone();
        sorted.sort();
        assert_eq!(got, sorted);
        assert!(got.iter().any(|l| l.contains("/refs\t")), "{got:?}");
        let other = skynbd_engine::keys::volume_prefix(crate::volume_id("another"));
        assert!(got.iter().all(|l| !l.contains(&other)), "{got:?}");
        // A key of 5 bytes put now: its size, and a time.
        let key = format!("{}x/odd", skynbd_engine::keys::volume_prefix(vol));
        store.put(&key, vec![1u8; 5].into()).await.expect("put");
        let got = objects_on(&store, vol).await.expect("objects");
        let line = got
            .iter()
            .find(|l| l.starts_with(&format!("obj\t{key}\t")))
            .expect("the new key");
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), 4, "{line}");
        assert_eq!(f[2], "5");
        assert!(
            f[3].parse::<u64>().expect("ms") > 1_600_000_000_000,
            "{line}"
        );
        assert_eq!(
            object_line(&Listed {
                key: "k".into(),
                size: None,
                mtime: None,
            }),
            "obj\tk\t-\t-"
        );
        assert_eq!(
            object_line(&Listed {
                key: "k".into(),
                size: Some(3),
                mtime: Some(9),
            }),
            "obj\tk\t3\t9"
        );
    }

    /// `objects` of a store that does not answer is the command's own
    /// error (exit 2).
    #[tokio::test]
    async fn objects_of_a_store_that_does_not_answer_is_an_error() {
        let (store, _, vol) = volume("objects-down").await;
        let faulty = FaultStore::new(store);
        faulty.arm(FaultOp::Any, "", 0).await;
        assert!(objects_on(&faulty, vol).await.is_err());
    }

    /// A volume the stand-in put: every ref's closure whole, `fsck` clean.
    #[tokio::test]
    async fn fsck_of_a_whole_volume_is_clean() {
        let (store, refs, vol) = volume("fsck-clean").await;
        let said = fsck_on(&store, refs.as_ref(), &Volume::plain(vol))
            .await
            .expect("fsck");
        assert_eq!(
            said,
            Said {
                lines: vec!["fsck\tclean".into()],
                code: 0
            }
        );
    }

    /// A segment of head's (and `snap/t`'s) taken away: `missing` names
    /// it once, though two refs reach it, and the exit is 1. A commit
    /// taken away: `missing` names the commit's key.
    /// Mutants: a finding with exit 0; a key printed once per ref; the
    /// count wrong; a missing object said `bad`.
    #[tokio::test]
    async fn fsck_names_what_a_refs_closure_misses() {
        let (store, refs, vol) = volume("fsck-seg").await;
        let segs = keys_of(&store, vol, "/seg/").await;
        assert_eq!(segs.len(), 1, "{segs:?}");
        store.delete(&segs[0]).await.expect("delete");
        let said = fsck_on(&store, refs.as_ref(), &Volume::plain(vol))
            .await
            .expect("fsck");
        assert_eq!(
            said,
            Said {
                lines: vec![
                    format!("missing\t{}", segs[0]),
                    "fsck\tmissing\t1\tbad\t0".into()
                ],
                code: 1
            }
        );

        let (store, refs, vol) = volume("fsck-commit").await;
        let head = refs
            .get(vol, "head")
            .await
            .expect("get")
            .expect("head")
            .commit;
        let key = skynbd_engine::keys::commit(vol, &head);
        store.delete(&key).await.expect("delete");
        let said = fsck_on(&store, refs.as_ref(), &Volume::plain(vol))
            .await
            .expect("fsck");
        assert_eq!(said.code, 1);
        assert_eq!(said.lines[0], format!("missing\t{key}"));
        assert_eq!(
            said.lines.last().map(String::as_str),
            Some("fsck\tmissing\t1\tbad\t0")
        );
    }

    /// A node that does not decode: `bad` names each ref that reaches
    /// it, with why on one line, and the exit is 1.
    #[tokio::test]
    async fn fsck_says_bad_for_an_object_that_does_not_read() {
        let (store, refs, vol) = volume("fsck-bad").await;
        let nodes = keys_of(&store, vol, "/node/").await;
        assert!(!nodes.is_empty());
        for k in &nodes {
            store
                .put(k, b"not\ta node\nat all".to_vec().into())
                .await
                .expect("put");
        }
        let said = fsck_on(&store, refs.as_ref(), &Volume::plain(vol))
            .await
            .expect("fsck");
        assert_eq!(said.code, 1, "{said:?}");
        let bad: Vec<&String> = said
            .lines
            .iter()
            .filter(|l| l.starts_with("bad\t"))
            .collect();
        let names: Vec<&str> = bad
            .iter()
            .map(|l| l.split('\t').nth(1).expect("a ref"))
            .collect();
        assert_eq!(names, ["head", "snap/t"], "{said:?}");
        assert!(bad.iter().all(|l| l.split('\t').count() == 3), "{bad:?}");
        assert_eq!(
            said.lines.last().map(String::as_str),
            Some("fsck\tmissing\t0\tbad\t2")
        );
    }

    /// A reason is one field of one line, whatever it holds; a store
    /// that did not answer is told alone or wrapped by the engine.
    #[test]
    fn a_reason_is_one_field_and_no_answer_is_told() {
        assert_eq!(one_field("a\tb\nc\rd"), "a b c d");
        let gone =
            skynbd_engine::EngineError::Store(skynbd_store::StoreError::NotFound("k".into()));
        assert!(matches!(walk_of(&gone.to_string()), Walk::Missing("k")));
        let down = skynbd_store::StoreError::Backend("down".into());
        assert!(is_no_answer(&down.to_string()));
        assert!(is_no_answer(
            &skynbd_engine::EngineError::Store(down).to_string()
        ));
        assert!(matches!(walk_of("format: bad"), Walk::Bad));
    }

    /// A store that does not answer is the command's own error (2), not
    /// a finding.
    #[tokio::test]
    async fn fsck_of_a_store_that_does_not_answer_is_an_error() {
        let (store, refs, vol) = volume("fsck-down").await;
        let faulty = FaultStore::new(store);
        faulty.arm(FaultOp::Any, "/seg/", 0).await;
        assert!(fsck_on(&faulty, refs.as_ref(), &Volume::plain(vol))
            .await
            .is_err());
        assert!(fsck_exact_on(&faulty, refs.as_ref(), &Volume::plain(vol))
            .await
            .is_err());
    }

    /// Swept to its roots, the volume is exact.
    #[tokio::test]
    async fn fsck_exact_of_a_swept_volume_is_clean() {
        let (store, refs, vol) = volume("exact-clean").await;
        swept(&store, &refs, vol).await;
        let said = fsck_exact_on(&store, refs.as_ref(), &Volume::plain(vol))
            .await
            .expect("fsck --exact");
        assert_eq!(
            said,
            Said {
                lines: vec!["fsck\tclean".into()],
                code: 0
            }
        );
    }

    /// Before a sweep, the stand-in's own older commits are extra; a key
    /// planted under the prefix is extra; a segment taken away is
    /// missing; the exit is 1 for each.
    /// Mutants: extras not printed; plain fsck's walk in place of the
    /// exact one; the count of either wrong.
    #[tokio::test]
    async fn fsck_exact_names_extra_and_missing_keys() {
        let (store, refs, vol) = volume("exact-extra").await;
        swept(&store, &refs, vol).await;
        let planted = format!(
            "{}seg/00000000000000000000000000",
            skynbd_engine::keys::volume_prefix(vol)
        );
        store.put(&planted, vec![0u8; 8].into()).await.expect("put");
        let said = fsck_exact_on(&store, refs.as_ref(), &Volume::plain(vol))
            .await
            .expect("fsck --exact");
        assert_eq!(
            said,
            Said {
                lines: vec![
                    format!("extra\t{planted}"),
                    "fsck\tmissing\t0\textra\t1".into()
                ],
                code: 1
            }
        );
        store.delete(&planted).await.expect("delete");
        let segs = keys_of(&store, vol, "/seg/").await;
        assert_eq!(segs.len(), 1, "{segs:?}");
        store.delete(&segs[0]).await.expect("delete");
        let said = fsck_exact_on(&store, refs.as_ref(), &Volume::plain(vol))
            .await
            .expect("fsck --exact");
        assert_eq!(said.code, 1);
        assert!(
            said.lines.contains(&format!("missing\t{}", segs[0])),
            "{said:?}"
        );
        assert!(
            said.lines.iter().all(|l| !l.starts_with("extra")),
            "{said:?}"
        );
        let last = said.lines.last().expect("a summary");
        assert!(
            last.starts_with("fsck\tmissing\t") && last.ends_with("\textra\t0"),
            "{last}"
        );
        let n: usize = last.split('\t').nth(2).expect("N").parse().expect("N");
        assert_eq!(n, said.lines.len() - 1);
    }

    /// Head moved on once (the commit returned), then twice more, so
    /// that the returned commit is neither a ref, head, nor head's
    /// parent; with `pinned`, a reader's row not expired holds it first.
    async fn passed_by(store: &MemoryStore, refs: &Refs, vol: VolumeId, pinned: bool) -> [u8; 32] {
        let volume = Volume::plain(vol);
        let moved = |group| {
            crate::move_head_on(
                store.clone(),
                Arc::clone(refs),
                &volume,
                0,
                Some(group),
                None,
                None,
            )
        };
        let passed = moved(5).await.expect("move-head").expect("its head");
        if pinned {
            refs.transact(
                vol,
                vec![RefOp::MetaPut {
                    key: reader_key("r"),
                    value: ReaderRow {
                        expires_ms: u64::MAX / 2,
                        commits: vec![passed],
                    }
                    .encode(),
                }],
            )
            .await
            .expect("the reader's row");
        }
        for group in [7, 9] {
            moved(group).await.expect("move-head").expect("its head");
        }
        passed
    }

    /// The exact check roots what SkyZFS roots: a reader's pin not
    /// expired keeps a commit no ref names (the sweep keeps it, and it
    /// is not extra; with no pin the sweep takes it); a row that does not
    /// read refuses the check (exit 1).
    /// Mutants: the engine's plain refs in place of `gc::Roots`; a
    /// refusal printed as clean, or with exit 0.
    #[tokio::test]
    async fn fsck_exact_roots_as_skyzfs_does() {
        let (store, refs, vol) = volume("exact-nopin").await;
        let passed = passed_by(&store, &refs, vol, false).await;
        swept(&store, &refs, vol).await;
        let key = skynbd_engine::keys::commit(vol, &passed);
        assert!(!store.exists(&key).await.expect("exists"), "no pin: swept");

        let (store, refs, vol) = volume("exact-pin").await;
        let passed = passed_by(&store, &refs, vol, true).await;
        swept(&store, &refs, vol).await;
        let key = skynbd_engine::keys::commit(vol, &passed);
        assert!(store.exists(&key).await.expect("exists"), "kept by the pin");
        let said = fsck_exact_on(&store, refs.as_ref(), &Volume::plain(vol))
            .await
            .expect("fsck --exact");
        assert_eq!(said.lines, ["fsck\tclean"], "{said:?}");
        assert_eq!(said.code, 0);
        refs.transact(
            vol,
            vec![RefOp::MetaPut {
                key: reader_key("r"),
                value: vec![1, 0, 0],
            }],
        )
        .await
        .expect("a row that does not read");
        let said = fsck_exact_on(&store, refs.as_ref(), &Volume::plain(vol))
            .await
            .expect("fsck --exact");
        assert_eq!(said.code, 1, "{said:?}");
        assert_eq!(said.lines.len(), 2, "{said:?}");
        assert!(said.lines[0].starts_with("refused\t"), "{said:?}");
        assert!(said.lines[0].contains("skyzfs/reader/r"), "{said:?}");
        assert_eq!(said.lines[1], "fsck\trefused");
    }

    /// `rows --prefix P`: the meta rows under P, in the object's order,
    /// each as `decode-refs` prints it, and no other row; the empty
    /// prefix gives every meta row.
    /// Mutants: rows of another prefix printed; the hash or the length of
    /// another row; refs or pins printed.
    #[tokio::test]
    async fn rows_prints_the_meta_rows_under_a_prefix() {
        let (store, refs, vol) = volume("rows").await;
        refs.transact(
            vol,
            vec![
                RefOp::MetaPut {
                    key: "skyzfs/reader/b".into(),
                    value: vec![2; 7],
                },
                RefOp::MetaPut {
                    key: "skyzfs/reader/a".into(),
                    value: vec![1; 3],
                },
                RefOp::MetaPut {
                    key: "skyzfs/snap/t".into(),
                    value: vec![9; 4],
                },
            ],
        )
        .await
        .expect("rows");
        let body = store.get(&refs_key(vol), None).await.expect("the object");
        let every: Vec<String> =
            crate::decode_refs_lines(&body, &Volume::plain(crate::volume_id("any")))
                .expect("decodes")
                .into_iter()
                .filter(|l| l.starts_with("meta\t"))
                .collect();
        let under = |p: &str| -> Vec<String> {
            every
                .iter()
                .filter(|l| l.split('\t').nth(1).is_some_and(|k| k.starts_with(p)))
                .cloned()
                .collect()
        };
        let got = rows_on(&store, &Volume::plain(vol), "skyzfs/reader/")
            .await
            .expect("rows");
        assert_eq!(got, under("skyzfs/reader/"));
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got.contains(&format!(
            "meta\tskyzfs/reader/a\t3\t{}",
            blake3::hash(&[1; 3]).to_hex()
        )));
        assert!(got.contains(&format!(
            "meta\tskyzfs/reader/b\t7\t{}",
            blake3::hash(&[2; 7]).to_hex()
        )));
        assert_eq!(
            rows_on(&store, &Volume::plain(vol), "")
                .await
                .expect("rows"),
            every
        );
        assert_eq!(
            rows_on(&store, &Volume::plain(vol), "nothing/")
                .await
                .expect("rows"),
            Vec::<String>::new()
        );
        assert_eq!(
            rows_lines(
                &body,
                &Volume::plain(crate::volume_id("any")),
                "skyzfs/snap/"
            )
            .expect("rows"),
            under("skyzfs/snap/")
        );
    }

    /// No refs object, or one that does not decode: the command's own
    /// error (exit 2).
    #[tokio::test]
    async fn rows_of_no_refs_object_is_an_error() {
        let store = MemoryStore::new();
        let vol = crate::volume_id("rows-none");
        assert!(rows_on(&store, &Volume::plain(vol), "").await.is_err());
        store
            .put(&refs_key(vol), b"not a refs object".to_vec().into())
            .await
            .expect("put");
        assert!(rows_on(&store, &Volume::plain(vol), "").await.is_err());
        assert!(rows_lines(b"x", &Volume::plain(crate::volume_id("any")), "").is_err());
    }

    /// `s` as node B's command line, with `--plain` where it gives no
    /// choice of its own: every command takes one since step f10, and
    /// these tests are of the plain options.
    fn args(s: &str) -> Vec<String> {
        let mut words: Vec<String> = s.split_whitespace().map(String::from).collect();
        if !words
            .iter()
            .any(|w| w == "--plain" || w == "--passphrase-file")
        {
            words.push("--plain".into());
        }
        words
    }

    /// The options: `objects` and `fsck` need only the volume, `fsck`
    /// takes the flag `--exact`, `rows` needs `--prefix`; neither option
    /// is taken by another command.
    #[test]
    fn the_store_commands_take_their_options() {
        let base = "--endpoint http://x --bucket b --volume v";
        let parse = |s: &str| crate::parse(&args(s));
        assert!(parse(&format!("objects {base}")).is_ok());
        assert!(parse("objects --endpoint http://x --bucket b").is_err());
        let a = parse(&format!("fsck {base}")).expect("fsck");
        assert!(!a.exact);
        let a = parse(&format!("fsck --exact {base}")).expect("fsck --exact");
        assert!(a.exact);
        let a = parse(&format!("fsck {base} --exact")).expect("fsck --exact last");
        assert!(a.exact);
        assert!(parse(&format!("objects {base} --exact")).is_err());
        assert!(parse(&format!("get {base} --ref head --out o --exact")).is_err());
        let a = parse(&format!("rows {base} --prefix skyzfs/reader/")).expect("rows");
        assert_eq!(a.prefix.as_deref(), Some("skyzfs/reader/"));
        assert!(parse(&format!("rows {base}")).is_err());
        assert!(parse(&format!("refs {base} --prefix p")).is_err());
        assert!(parse(&format!("fsck {base} --prefix p")).is_err());
        let a = crate::parse(&[
            "rows".into(),
            "--endpoint".into(),
            "http://x".into(),
            "--bucket".into(),
            "b".into(),
            "--volume".into(),
            "v".into(),
            "--prefix".into(),
            String::new(),
            "--plain".into(),
        ])
        .expect("an empty prefix: every row");
        assert_eq!(a.prefix.as_deref(), Some(""));
    }
}
