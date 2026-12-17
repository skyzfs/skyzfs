//! The crate's one error type.

use std::ops::Range;

/// What failed its authentication, for the status's `auth_failures` by
/// kind (the note's §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthKind {
    /// A segment's frame: its GCM tag.
    Frame,
    /// A sealed small object: its GCM tag.
    Object,
    /// A superblock: its MAC, or a field the MAC covers that is not what
    /// the key held says (step 8 of §5).
    Superblock,
}

impl std::fmt::Display for AuthKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AuthKind::Frame => "a segment's frame",
            AuthKind::Object => "a sealed object",
            AuthKind::Superblock => "the superblock",
        })
    }
}

/// An error of this crate. None carries key material, a passphrase or
/// its length.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CryptError {
    /// Steps 3 to 5 of a start (§5) failed: a field out of bounds, the
    /// slot's check, its unwrap, the superblock's MAC, or the lineage, key
    /// id or KCV against what was expected. One value and one message
    /// whatever failed (review N7), so that the outside sees no
    /// difference.
    #[error("the passphrase does not open this volume, or its header is damaged")]
    DoesNotOpen,
    /// Bytes that failed their authentication: never taken.
    #[error("{0} failed its authentication")]
    Auth(AuthKind),
    /// The stored bytes end before the plaintext asked: where a tree
    /// points past a segment cut short (§3.4). Never other bytes.
    #[error("a short read: plaintext {asked:?} asked, the bytes returned end at {ends}")]
    Short {
        /// The plaintext range asked.
        asked: Range<u64>,
        /// The plaintext offset where the bytes returned end.
        ends: u64,
    },
    /// Stored bytes that are not a segment's frames as asked: more bytes
    /// than the frames asked, or a last frame of fewer than 17 bytes.
    #[error("not a segment's frames: {0}")]
    Frames(String),
    /// A range whose start is above its end, or whose frames' stored
    /// bytes lie past `u64::MAX`.
    #[error("a range that cannot be read: {0:?}")]
    BadRange(Range<u64>),
    /// Argon2id parameters outside the floor and the ceiling (Q5), given
    /// to make a slot or to the KDF itself.
    #[error("Argon2id parameters out of bounds: {0}")]
    Params(String),
    /// The operating system gave no random bytes (a volume key, a salt).
    #[error("no random bytes from the operating system: {0}")]
    NoRandomness(String),
    /// The KDF could not run: its memory could not be had. Not a verdict
    /// on a passphrase or a header.
    #[error("the KDF could not run: {0}")]
    Kdf(String),
    /// An empty passphrase given to make a slot: no slot is made from
    /// one (M4.5d, the note's §10).
    #[error("an empty passphrase makes no slot")]
    EmptyPassphrase,
    /// A primitive refused what this crate gave it, which this crate's
    /// own lengths rule out.
    #[error("a primitive refused its input: {0}")]
    Crypto(&'static str),
}
