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

#![allow(unsafe_code)]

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
    /// Pages of their own, marked `MADV_DONTDUMP`.
    #[cfg(target_os = "linux")]
    Pages(pages::Pages),
    /// The heap: on other systems, or where no page could be had.
    Heap(Zeroizing<Box<[u8]>>),
}

impl Store {
    /// The whole store: at least the secret's capacity, zeroed when made.
    fn whole(&self) -> &[u8] {
        match self {
            #[cfg(target_os = "linux")]
            Store::Pages(p) => p.bytes(),
            Store::Heap(b) => b,
        }
    }

    fn whole_mut(&mut self) -> &mut [u8] {
        match self {
            #[cfg(target_os = "linux")]
            Store::Pages(p) => p.bytes_mut(),
            Store::Heap(b) => b,
        }
    }
}

impl Secret {
    /// An empty secret that can hold `cap` bytes, on a page of its own
    /// where the system has one.
    pub fn with_capacity(cap: usize) -> Secret {
        #[cfg(target_os = "linux")]
        if let Some(p) = pages::Pages::map(cap) {
            return Secret {
                store: Store::Pages(p),
                cap,
                len: 0,
            };
        }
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
            #[cfg(target_os = "linux")]
            Store::Pages(p) => p.marked(),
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

#[cfg(target_os = "linux")]
mod pages {
    use std::ptr::NonNull;

    use rustix::mm::{madvise, mmap_anonymous, munmap, Advice, MapFlags, ProtFlags};
    use zeroize::Zeroize;

    /// An anonymous private mapping of whole pages, readable and
    /// writable, that this value alone reaches; unmapped on drop.
    pub(super) struct Pages {
        at: NonNull<u8>,
        len: usize,
        marked: bool,
    }

    // SAFETY: the mapping belongs to this value alone, as a `Box<[u8]>`'s
    // memory belongs to it: nothing else holds its address, and it is
    // reached only through `&self` (read) and `&mut self` (write), so the
    // borrow rules order every access across threads.
    unsafe impl Send for Pages {}
    // SAFETY: as above; `&Pages` gives only shared reads of plain bytes.
    unsafe impl Sync for Pages {}

    impl Pages {
        /// Pages for `cap` bytes (at least one page), marked
        /// `MADV_DONTDUMP`; `None` where the mapping cannot be had.
        pub(super) fn map(cap: usize) -> Option<Pages> {
            let len = cap
                .max(1)
                .checked_next_multiple_of(rustix::param::page_size())?;
            // SAFETY: a new anonymous private mapping with no address
            // asked for: the kernel places it where nothing of this
            // process is mapped, so it aliases no memory Rust knows of.
            // Its pages are zero-filled, so every byte is initialised.
            let at = unsafe {
                mmap_anonymous(
                    std::ptr::null_mut(),
                    len,
                    ProtFlags::READ | ProtFlags::WRITE,
                    MapFlags::PRIVATE,
                )
            }
            .ok()?;
            let at = NonNull::new(at.cast::<u8>())?;
            // SAFETY: the advice is given on the whole of the mapping just
            // made, which nothing else reaches; MADV_DONTDUMP changes what
            // a core dump holds and nothing of the memory's content.
            let marked = unsafe { madvise(at.as_ptr().cast(), len, Advice::LinuxDontDump) }.is_ok();
            Some(Pages { at, len, marked })
        }

        /// Whether `MADV_DONTDUMP` was taken.
        pub(super) fn marked(&self) -> bool {
            self.marked
        }

        pub(super) fn bytes(&self) -> &[u8] {
            // SAFETY: `at` is the start of a live mapping of `len` bytes,
            // readable and initialised (zero-filled when made, written
            // only through `bytes_mut`), unmapped only by `drop`; the
            // shared borrow of `self` keeps any `&mut` away for the
            // slice's life.
            unsafe { std::slice::from_raw_parts(self.at.as_ptr(), self.len) }
        }

        pub(super) fn bytes_mut(&mut self) -> &mut [u8] {
            // SAFETY: as in `bytes`, and the mapping is writable; the
            // exclusive borrow of `self` makes this the only reference to
            // it for the slice's life.
            unsafe { std::slice::from_raw_parts_mut(self.at.as_ptr(), self.len) }
        }
    }

    impl Drop for Pages {
        fn drop(&mut self) {
            self.bytes_mut().zeroize();
            // SAFETY: the mapping made in `map`, of `len` bytes, unmapped
            // once: this value is its only owner, and no reference to its
            // bytes outlives the value. An error leaves it mapped (and
            // cleared), which is a leak and not unsound.
            let _ = unsafe { munmap(self.at.as_ptr().cast(), self.len) };
        }
    }
}
