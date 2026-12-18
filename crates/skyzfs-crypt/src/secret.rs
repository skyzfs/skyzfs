//! NOT BUILT: the pages are not mapped yet; every secret is on the heap.
//!
//! The secret page (M4.5f1; `docs/skyzfs-m4-encryption-daemon-plan.md`
//! §1.5, Q2 = (a)): bytes kept where a core dump leaves them out.
//!
//! **This is the crate's one module with `unsafe`** (the crate denies it
//! everywhere else): on Linux a [`Secret`]'s bytes are an anonymous
//! private mapping of whole pages of its own, marked `MADV_DONTDUMP` when
//! it is made, cleared and unmapped when it is dropped. Every `unsafe`
//! block says why it is sound, and the API is safe.
//!
//! Why: a process that has cleared `PR_SET_DUMPABLE` is still dumped
//! (to a core owned by root) where `fs.suid_dumpable` is 2, as Ubuntu's
//! `apport` sets it; the pages marked `dd` in `/proc/<pid>/smaps` are left
//! out of that core. On every other system (Windows included) a
//! [`Secret`] is a buffer on the heap, cleared on drop, and
//! [`Secret::dont_dump`] says `false`; so is it on Linux in the one case
//! where the mapping cannot be had (no memory for a page), rather than
//! fail the caller.
//!
//! A mapping costs a page or more per secret; a process holds a few (a
//! volume key, a passphrase while it is read and used).

use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// Bytes of a fixed capacity, kept on a page left out of a core dump
/// where the system has one (the module's docs), cleared on drop. The
/// capacity is fixed when it is made: nothing here grows it, so no copy
/// of the bytes is ever left behind in freed memory. Its `Debug` shows
/// nothing of it.
pub struct Secret {
    store: Store,
    cap: usize,
    len: usize,
}

/// Where a secret's bytes are.
enum Store {
    /// The heap: on other systems, or where no page could be had.
    Heap(Zeroizing<Box<[u8]>>),
}

impl Store {
    /// The whole store: at least the secret's capacity, zeroed when made.
    fn whole(&self) -> &[u8] {
        match self {
            Store::Heap(b) => b,
        }
    }

    fn whole_mut(&mut self) -> &mut [u8] {
        match self {
            Store::Heap(b) => b,
        }
    }
}

impl Secret {
    /// An empty secret that can hold `cap` bytes, on a page of its own
    /// where the system has one.
    pub fn with_capacity(cap: usize) -> Secret {
        Secret {
            store: Store::Heap(Zeroizing::new(vec![0u8; cap].into_boxed_slice())),
            cap,
            len: 0,
        }
    }

    /// A secret holding a copy of `bytes`, of their length (the caller
    /// clears its own).
    pub fn from_slice(bytes: &[u8]) -> Secret {
        let mut s = Secret::with_capacity(bytes.len());
        s.spare_mut().copy_from_slice(bytes);
        s.len = bytes.len();
        s
    }

    /// The bytes it can hold, fixed when it was made.
    pub fn capacity(&self) -> usize {
        self.cap
    }

    /// The bytes it holds.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it holds no byte.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The bytes it holds.
    pub fn as_bytes(&self) -> &[u8] {
        &self.store.whole()[..self.len]
    }

    /// The bytes it holds, to change in place.
    pub fn as_mut_bytes(&mut self) -> &mut [u8] {
        let len = self.len;
        &mut self.store.whole_mut()[..len]
    }

    /// The room after the bytes it holds, up to its capacity: zeroed
    /// bytes, or what [`Secret::truncate`] cleared. A read fills it, then
    /// [`Secret::mark_filled`] takes what it filled.
    pub fn spare_mut(&mut self) -> &mut [u8] {
        let (len, cap) = (self.len, self.cap);
        &mut self.store.whole_mut()[len..cap]
    }

    /// Take the first `n` bytes of the spare room as held. `false`, and
    /// nothing changed, where `n` is more than the spare room.
    pub fn mark_filled(&mut self, n: usize) -> bool {
        match self.len.checked_add(n) {
            Some(len) if len <= self.cap => {
                self.len = len;
                true
            }
            _ => false,
        }
    }

    /// Hold only the first `len` bytes: the rest are cleared. Nothing
    /// where it holds `len` or fewer.
    pub fn truncate(&mut self, len: usize) {
        if len < self.len {
            let old = self.len;
            self.store.whole_mut()[len..old].zeroize();
            self.len = len;
        }
    }

    /// Whether its bytes are on pages marked `MADV_DONTDUMP`: on Linux,
    /// where the mapping and the advice were had; never elsewhere.
    pub fn dont_dump(&self) -> bool {
        match &self.store {
            Store::Heap(_) => false,
        }
    }
}

impl Zeroize for Secret {
    /// Every byte of its capacity cleared; it holds as many bytes as
    /// before, each 0 (as a key's array would).
    fn zeroize(&mut self) {
        let cap = self.cap;
        self.store.whole_mut()[..cap].zeroize();
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl ZeroizeOnDrop for Secret {}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}
