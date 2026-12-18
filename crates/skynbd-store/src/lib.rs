//! `ObjectStore`: the S3 seam (design §3.1).
//!
//! Two production-relevant implementations are planned:
//! - `S3Store` (aws-sdk-s3, path-style for MinIO) — TODO(M1)
//! - `FaultStore` wrapper (latency/error/kill-point injection for the
//!   crash-point matrix, design §14.2) — TODO(M1)
//!
//! `MemoryStore` ships now so every layer above can be developed and
//! tested without network.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use bytes::Bytes;
use tokio::sync::RwLock;

mod fault;
pub use fault::{FaultOp, FaultStore, FaultWhen};

pub mod meter;
pub use meter::{CryptoBytes, KeyKind, Meter, MeteredStore, Outcome, SdkCounting, View};

#[cfg(feature = "s3")]
mod s3;
#[cfg(feature = "s3")]
pub use s3::S3Store;

#[derive(Debug, Clone, thiserror::Error)]
pub enum StoreError {
    #[error("object not found: {0}")]
    NotFound(String),
    #[error("range {range:?} out of bounds for object of len {len}")]
    BadRange { range: Range<u64>, len: u64 },
    /// A conditional write lost: the object changed (or appeared) since
    /// the version the caller read. Retryable by re-reading.
    #[error("precondition failed on {0}: concurrent write")]
    PreconditionFailed(String),
    /// The backend cannot do conditional writes at all — a capability,
    /// not a transient state. Callers probe for this at startup rather
    /// than discovering it mid-transaction.
    #[error("conditional writes unsupported: {0}")]
    Unsupported(&'static str),
    #[error("backend error: {0}")]
    Backend(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// One key of a listing with what the store says of it
/// ([`ObjectStore::list_sized`], M4.4): its last-modified time in Unix
/// milliseconds and its size in bytes, each `None` where the store does
/// not say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// The key.
    pub key: String,
    /// The last-modified time, Unix ms (S3: `LastModified`).
    pub mtime: Option<u64>,
    /// The object's size in bytes (S3: `Size`).
    pub size: Option<u64>,
}

/// Concurrency guard for [`ObjectStore::put_if`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Precondition {
    /// Replace only this exact version (an etag from
    /// [`ObjectStore::get_versioned`]).
    IfMatch(String),
    /// Create only if the key does not exist.
    IfNoneMatch,
}

/// Minimal object-store surface the engine needs (design §11: no crate
/// outside `skynbd-store` knows about S3).
#[async_trait::async_trait]
pub trait ObjectStore: Send + Sync {
    /// Idempotent full-object write (keys are content-addressed or ULID-unique).
    async fn put(&self, key: &str, data: Bytes) -> Result<()>;
    /// Full read, or a byte-range read when `range` is set (design §7.2).
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes>;
    async fn exists(&self, key: &str) -> Result<bool>;
    /// Ordered key listing under a prefix (GC sweep, recovery).
    async fn list(&self, prefix: &str) -> Result<Vec<String>>;
    async fn delete(&self, key: &str) -> Result<()>;

    /// [`Self::list`] plus each key's last-modified time in Unix ms,
    /// where the backend knows it (S3: `LastModified`). `None` is legal
    /// and means "unknown" — a caller using the mtime as a scan bound
    /// (design D-M4) must treat `None` as possibly-new and read the
    /// object. The default keeps simple backends simple.
    async fn list_with_mtime(&self, prefix: &str) -> Result<Vec<(String, Option<u64>)>> {
        Ok(self
            .list(prefix)
            .await?
            .into_iter()
            .map(|k| (k, None))
            .collect())
    }

    /// [`Self::list_with_mtime`] plus each object's size, where the
    /// backend says it (S3's ListObjectsV2 does): the garbage collector's
    /// dead-slice account needs a segment's size, and a GET or HEAD per
    /// segment would cost a request each (M4.4, design note §6). The
    /// default says no size.
    async fn list_sized(&self, prefix: &str) -> Result<Vec<Listed>> {
        Ok(self
            .list_with_mtime(prefix)
            .await?
            .into_iter()
            .map(|(key, mtime)| Listed {
                key,
                mtime,
                size: None,
            })
            .collect())
    }

    /// Full read plus the object's version (S3: the ETag) — the token
    /// [`Self::put_if`] guards against. Optional capability (design
    /// D-M1): backends that cannot provide it return
    /// [`StoreError::Unsupported`], and callers that need it probe first.
    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String)> {
        let _ = key;
        Err(StoreError::Unsupported("get_versioned"))
    }

    /// Conditional full-object write: the compare-and-swap primitive the
    /// object ref store is built on (design D-M1). Returns the new
    /// version. A lost race is [`StoreError::PreconditionFailed`] —
    /// re-read and retry; an incapable backend is
    /// [`StoreError::Unsupported`].
    async fn put_if(&self, key: &str, data: Bytes, pre: Precondition) -> Result<String> {
        let _ = (key, data, pre);
        Err(StoreError::Unsupported("put_if"))
    }
}

/// Delegation through `Arc`, enabling type-erased `Arc<dyn ObjectStore>`
/// engines (the NBD server's registry holds these).
#[async_trait::async_trait]
impl<T: ObjectStore + ?Sized> ObjectStore for Arc<T> {
    async fn put(&self, key: &str, data: Bytes) -> Result<()> {
        (**self).put(key, data).await
    }
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes> {
        (**self).get(key, range).await
    }
    async fn exists(&self, key: &str) -> Result<bool> {
        (**self).exists(key).await
    }
    async fn list(&self, prefix: &str) -> Result<Vec<String>> {
        (**self).list(prefix).await
    }
    async fn delete(&self, key: &str) -> Result<()> {
        (**self).delete(key).await
    }
    async fn list_with_mtime(&self, prefix: &str) -> Result<Vec<(String, Option<u64>)>> {
        (**self).list_with_mtime(prefix).await
    }
    async fn list_sized(&self, prefix: &str) -> Result<Vec<Listed>> {
        (**self).list_sized(prefix).await
    }
    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String)> {
        (**self).get_versioned(key).await
    }
    async fn put_if(&self, key: &str, data: Bytes, pre: Precondition) -> Result<String> {
        (**self).put_if(key, data, pre).await
    }
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock before Unix epoch")
        .as_millis() as u64
}

/// A stored object: bytes, monotonically increasing per-key version
/// (the etag), and write time in Unix ms (`list_with_mtime`).
type Stored = (Bytes, u64, u64);

/// In-memory `ObjectStore` for tests and fast local development.
#[derive(Debug, Default, Clone)]
pub struct MemoryStore {
    inner: Arc<RwLock<BTreeMap<String, Stored>>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn object_count(&self) -> usize {
        self.inner.read().await.len()
    }
}

#[async_trait::async_trait]
impl ObjectStore for MemoryStore {
    async fn put(&self, key: &str, data: Bytes) -> Result<()> {
        let mut map = self.inner.write().await;
        let version = map.get(key).map(|(_, v, _)| v + 1).unwrap_or(0);
        map.insert(key.to_string(), (data, version, unix_ms()));
        Ok(())
    }

    /// A range is answered as S3 answers it
    /// ([`conformance::exercise_ranges_past_the_end`]): clamped to the
    /// object's end, a bad range where a non-empty one starts at or past
    /// it, and empty where it is empty.
    async fn get(&self, key: &str, range: Option<Range<u64>>) -> Result<Bytes> {
        if let Some(r) = &range {
            if r.start > r.end {
                return Err(StoreError::BadRange {
                    range: r.clone(),
                    len: 0,
                });
            }
            if r.start == r.end {
                return Ok(Bytes::new());
            }
        }
        let map = self.inner.read().await;
        let (data, _, _) = map
            .get(key)
            .ok_or_else(|| StoreError::NotFound(key.to_string()))?;
        match range {
            None => Ok(data.clone()),
            Some(r) => {
                let len = data.len() as u64;
                if r.start >= len {
                    return Err(StoreError::BadRange { range: r, len });
                }
                Ok(data.slice(r.start as usize..r.end.min(len) as usize))
            }
        }
    }

    async fn exists(&self, key: &str) -> Result<bool> {
        Ok(self.inner.read().await.contains_key(key))
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>> {
        Ok(self
            .inner
            .read()
            .await
            .range(prefix.to_string()..)
            .take_while(|(k, _)| k.starts_with(prefix))
            .map(|(k, _)| k.clone())
            .collect())
    }

    async fn delete(&self, key: &str) -> Result<()> {
        self.inner.write().await.remove(key);
        Ok(())
    }

    async fn list_with_mtime(&self, prefix: &str) -> Result<Vec<(String, Option<u64>)>> {
        Ok(self
            .inner
            .read()
            .await
            .range(prefix.to_string()..)
            .take_while(|(k, _)| k.starts_with(prefix))
            .map(|(k, (_, _, m))| (k.clone(), Some(*m)))
            .collect())
    }

    async fn list_sized(&self, prefix: &str) -> Result<Vec<Listed>> {
        Ok(self
            .inner
            .read()
            .await
            .range(prefix.to_string()..)
            .take_while(|(k, _)| k.starts_with(prefix))
            .map(|(k, (data, _, m))| Listed {
                key: k.clone(),
                mtime: Some(*m),
                size: Some(data.len() as u64),
            })
            .collect())
    }

    async fn get_versioned(&self, key: &str) -> Result<(Bytes, String)> {
        let map = self.inner.read().await;
        let (data, version, _) = map
            .get(key)
            .ok_or_else(|| StoreError::NotFound(key.to_string()))?;
        Ok((data.clone(), version.to_string()))
    }

    async fn put_if(&self, key: &str, data: Bytes, pre: Precondition) -> Result<String> {
        let mut map = self.inner.write().await;
        let current = map.get(key).map(|(_, v, _)| *v);
        let next = match (&pre, current) {
            (Precondition::IfNoneMatch, None) => 0,
            (Precondition::IfMatch(etag), Some(v)) if *etag == v.to_string() => v + 1,
            _ => return Err(StoreError::PreconditionFailed(key.to_string())),
        };
        map.insert(key.to_string(), (data, next, unix_ms()));
        Ok(next.to_string())
    }
}

/// Backend-agnostic conformance suite: every `ObjectStore` implementation
/// must pass this (memory in unit tests, S3/MinIO in the env-gated
/// integration test). Panics on violation.
pub mod conformance {
    use super::*;

    /// Conformance for the optional conditional-write capability (design
    /// D-M1). Only call on stores that claim it — the object ref store
    /// probes with `put_if(.., IfNoneMatch)` and treats `Unsupported` as
    /// "pick another backend", not a failure.
    pub async fn exercise_conditional_store(store: &dyn ObjectStore) {
        let k = "cond/probe";

        // Create-if-absent, exactly once.
        let e0 = store
            .put_if(k, Bytes::from_static(b"v0"), Precondition::IfNoneMatch)
            .await
            .expect("first conditional create");
        let dup = store
            .put_if(k, Bytes::from_static(b"x"), Precondition::IfNoneMatch)
            .await;
        assert!(
            matches!(dup, Err(StoreError::PreconditionFailed(_))),
            "second create must lose: {dup:?}"
        );

        // The read's version guards the next write.
        let (data, etag) = store.get_versioned(k).await.expect("get_versioned");
        assert_eq!(&data[..], b"v0");
        assert_eq!(etag, e0, "get must observe the version put_if returned");

        let e1 = store
            .put_if(
                k,
                Bytes::from_static(b"v1"),
                Precondition::IfMatch(etag.clone()),
            )
            .await
            .expect("if-match with current version");
        assert_ne!(e1, e0, "a successful write must change the version");

        // The old version is now stale.
        let stale = store
            .put_if(k, Bytes::from_static(b"x"), Precondition::IfMatch(etag))
            .await;
        assert!(
            matches!(stale, Err(StoreError::PreconditionFailed(_))),
            "stale etag must lose: {stale:?}"
        );

        // An unconditional overwrite invalidates outstanding etags too.
        store.put(k, Bytes::from_static(b"v2")).await.expect("put");
        let raced = store
            .put_if(k, Bytes::from_static(b"x"), Precondition::IfMatch(e1))
            .await;
        assert!(
            matches!(raced, Err(StoreError::PreconditionFailed(_))),
            "etag from before an unconditional put must lose: {raced:?}"
        );

        store.delete(k).await.expect("cleanup");
    }

    /// Conformance for [`ObjectStore::list_sized`] (M4.4): the same keys
    /// as [`ObjectStore::list`], in its order, each with its size where
    /// the store says one, and a size said is the object's length. A
    /// store that says sizes (`sizes`) must say one for every key.
    pub async fn exercise_list_sized(store: &dyn ObjectStore, sizes: bool) {
        let p = "conformance-sized/";
        for k in store.list(p).await.unwrap() {
            store.delete(&k).await.unwrap();
        }
        store
            .put(&format!("{p}b"), Bytes::from_static(b"twelve bytes"))
            .await
            .unwrap();
        store.put(&format!("{p}a"), Bytes::new()).await.unwrap();
        store
            .put(&format!("{p}c/d"), Bytes::from(vec![7u8; 4097]))
            .await
            .unwrap();
        let listed = store.list_sized(p).await.unwrap();
        let keys: Vec<String> = listed.iter().map(|l| l.key.clone()).collect();
        assert_eq!(keys, store.list(p).await.unwrap(), "the keys of list");
        for l in &listed {
            let len = store.get(&l.key, None).await.unwrap().len() as u64;
            match l.size {
                Some(size) => assert_eq!(size, len, "the size of {}", l.key),
                None => assert!(!sizes, "{} listed with no size", l.key),
            }
        }
        for k in keys {
            store.delete(&k).await.unwrap();
        }
    }

    /// The contract for a ranged GET that reaches the end of the object
    /// (M4.5b; the encryption design's §3.4 and its test 4), on `key`,
    /// which holds the 11 bytes `hello world`:
    ///
    /// - a range whose start is inside the object and whose end is past
    ///   it returns the bytes from its start to the object's end (S3's
    ///   answer to an HTTP range past the end, RFC 9110 §14.1.2);
    /// - a non-empty range whose start is at or past the end is
    ///   [`StoreError::BadRange`] (S3's 416), whose `len` may be 0 for
    ///   "not known";
    /// - an empty range is empty, wherever it starts: a store may answer
    ///   it without asking for the object;
    /// - a range whose start is above its end is [`StoreError::BadRange`].
    ///
    /// A reader that does not know an object's length (the frames of an
    /// encrypted segment, whose last frame is short) asks past the end
    /// and checks what came back.
    pub async fn exercise_ranges_past_the_end(store: &dyn ObjectStore, key: &str) {
        assert_eq!(
            store.get(key, Some(6..12)).await.expect("end one past"),
            Bytes::from_static(b"world"),
            "a range that ends past the object returns the bytes to its end"
        );
        assert_eq!(
            store
                .get(key, Some(0..1 << 20))
                .await
                .expect("end far past"),
            Bytes::from_static(b"hello world"),
        );
        assert_eq!(
            store.get(key, Some(10..1 << 40)).await.expect("last byte"),
            Bytes::from_static(b"d"),
        );
        for start in [11, 12, 1 << 20] {
            let got = store.get(key, Some(start..start + 4)).await;
            assert!(
                matches!(got, Err(StoreError::BadRange { .. })),
                "a range that starts at {start}, at or past the end of 11 bytes: {got:?}"
            );
        }
        for at in [11, 12] {
            assert_eq!(
                store.get(key, Some(at..at)).await.expect("empty range"),
                Bytes::new(),
                "an empty range at {at} is empty"
            );
        }
        #[allow(clippy::reversed_empty_ranges)]
        let inverted = store.get(key, Some(5..3)).await;
        assert!(
            matches!(inverted, Err(StoreError::BadRange { .. })),
            "a start above the end: {inverted:?}"
        );
    }

    /// [`exercise_ranges_past_the_end`]'s contract on an object of zero
    /// bytes, put at `key` and deleted again (the third non-blocking item
    /// of #321's review): every non-empty range starts at or past its
    /// end, so each is [`StoreError::BadRange`] (S3's 416); an empty range
    /// and the whole object are empty.
    pub async fn exercise_ranges_of_an_empty_object(store: &dyn ObjectStore, key: &str) {
        store
            .put(key, Bytes::new())
            .await
            .expect("put an empty object");
        assert_eq!(store.get(key, None).await.expect("whole"), Bytes::new());
        for range in [0..1, 0..4096, 0..1 << 40, 1..2, 4096..8192] {
            let got = store.get(key, Some(range.clone())).await;
            assert!(
                matches!(got, Err(StoreError::BadRange { .. })),
                "a range {range:?} of an empty object: {got:?}"
            );
        }
        for at in [0, 1, 4096] {
            assert_eq!(
                store.get(key, Some(at..at)).await.expect("empty range"),
                Bytes::new(),
                "an empty range at {at} of an empty object is empty"
            );
        }
        store.delete(key).await.expect("delete the empty object");
    }

    pub async fn exercise_object_store(store: &dyn ObjectStore) {
        let p = "conformance/";
        // Re-runnable against persistent backends: clear leftovers first.
        for k in store.list(p).await.unwrap() {
            store.delete(&k).await.unwrap();
        }

        // put/get roundtrip + idempotent overwrite
        let key = format!("{p}seg/a");
        store
            .put(&key, Bytes::from_static(b"hello world"))
            .await
            .unwrap();
        store
            .put(&key, Bytes::from_static(b"hello world"))
            .await
            .unwrap();
        assert_eq!(
            store.get(&key, None).await.unwrap(),
            Bytes::from_static(b"hello world")
        );

        // range get (byte-exact, half-open) + empty range
        assert_eq!(
            store.get(&key, Some(6..11)).await.unwrap(),
            Bytes::from_static(b"world")
        );
        assert_eq!(store.get(&key, Some(3..3)).await.unwrap(), Bytes::new());

        exercise_ranges_past_the_end(store, &key).await;
        exercise_ranges_of_an_empty_object(store, &format!("{p}empty")).await;

        // missing key
        assert!(matches!(
            store.get(&format!("{p}nope"), None).await,
            Err(StoreError::NotFound(_))
        ));
        assert!(!store.exists(&format!("{p}nope")).await.unwrap());
        assert!(store.exists(&key).await.unwrap());

        // list: prefix-scoped, ordered
        store
            .put(&format!("{p}node/b"), Bytes::new())
            .await
            .unwrap();
        store
            .put(&format!("{p}node/a"), Bytes::new())
            .await
            .unwrap();
        let nodes = store.list(&format!("{p}node/")).await.unwrap();
        assert_eq!(nodes, vec![format!("{p}node/a"), format!("{p}node/b")]);
        assert_eq!(store.list(p).await.unwrap().len(), 3);

        // delete: absent afterwards; deleting the absent is fine
        store.delete(&key).await.unwrap();
        assert!(!store.exists(&key).await.unwrap());
        store.delete(&key).await.unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_store_passes_conformance() {
        conformance::exercise_object_store(&MemoryStore::new()).await;
    }

    #[tokio::test]
    async fn memory_store_lists_sizes() {
        conformance::exercise_list_sized(&MemoryStore::new(), true).await;
    }

    #[tokio::test]
    async fn memory_store_passes_conditional_conformance() {
        conformance::exercise_conditional_store(&MemoryStore::new()).await;
    }

    #[tokio::test]
    async fn put_get_roundtrip_and_idempotent_overwrite() {
        let s = MemoryStore::new();
        s.put("v/seg/a", Bytes::from_static(b"hello"))
            .await
            .unwrap();
        s.put("v/seg/a", Bytes::from_static(b"hello"))
            .await
            .unwrap(); // idempotent re-PUT
        assert_eq!(
            s.get("v/seg/a", None).await.unwrap(),
            Bytes::from_static(b"hello")
        );
        assert_eq!(s.object_count().await, 1);
    }

    /// A range past the end is clamped to the end, and one that starts
    /// at or past the end is a bad range, as S3 answers them (M4.5b).
    #[tokio::test]
    async fn range_get_and_bounds() {
        let s = MemoryStore::new();
        s.put("k", Bytes::from_static(b"0123456789")).await.unwrap();
        assert_eq!(
            s.get("k", Some(2..5)).await.unwrap(),
            Bytes::from_static(b"234")
        );
        assert_eq!(
            s.get("k", Some(5..11)).await.unwrap(),
            Bytes::from_static(b"56789")
        );
        assert!(matches!(
            s.get("k", Some(10..11)).await,
            Err(StoreError::BadRange { len: 10, .. })
        ));
    }

    /// The same cases through the fault wrapper, which every crash test
    /// reads through (the encryption design's test 4).
    #[tokio::test]
    async fn fault_store_passes_conformance() {
        conformance::exercise_object_store(&FaultStore::new(MemoryStore::new())).await;
        conformance::exercise_conditional_store(&FaultStore::new(MemoryStore::new())).await;
    }

    #[tokio::test]
    async fn missing_key_is_not_found() {
        let s = MemoryStore::new();
        assert!(matches!(
            s.get("nope", None).await,
            Err(StoreError::NotFound(_))
        ));
        assert!(!s.exists("nope").await.unwrap());
    }

    #[tokio::test]
    async fn list_is_prefix_scoped_and_ordered() {
        let s = MemoryStore::new();
        for k in ["v1/node/b", "v1/node/a", "v1/seg/x", "v2/node/c"] {
            s.put(k, Bytes::new()).await.unwrap();
        }
        assert_eq!(
            s.list("v1/node/").await.unwrap(),
            vec!["v1/node/a", "v1/node/b"]
        );
        assert_eq!(s.list("v1/").await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn delete_then_absent() {
        let s = MemoryStore::new();
        s.put("k", Bytes::from_static(b"x")).await.unwrap();
        s.delete("k").await.unwrap();
        assert!(!s.exists("k").await.unwrap());
        s.delete("k").await.unwrap(); // deleting the absent is fine (GC batches)
    }
}
