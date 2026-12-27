//! What a start says of a region that it does not take up. No theorem
//! speaks of a text, so the verifier does not look here: what is refused,
//! and why, is [`Refused`], and that is proved.

use super::{Refused, MOST_CUTS_AT_START, OLDEST_READ, VERSION};

/// Why a region holds no state that can be taken up: `Refused`, as a
/// start says it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegionError {
    #[error("the region holds no cut state (no magic)")]
    Empty,
    #[error(
        "the cut state is of version {0}, and this daemon reads versions {OLDEST_READ} to {VERSION}"
    )]
    Version(u64),
    #[error("the cut state is of another volume: {0}")]
    Shape(String),
    /// The state was begun in another boot of the machine: a region
    /// kept on a file system that outlives a boot (the daemon's is on
    /// tmpfs, which does not), whose copies a crash may have lost.
    #[error("the cut state was begun in another boot")]
    Boot,
    /// The state is of a volume with another identity: one made again
    /// in the same directory, whose run directory is the same.
    #[error("the cut state is of another volume (its identity differs)")]
    Identity,
    /// The volume was opened again after the instance that kept the
    /// state: by a start that held no cuts, by one with another run
    /// directory, or by one lost before it took the state up or began
    /// a new one. What that open served, or what it heard of the
    /// copies, the state does not know.
    #[error("the volume was opened after the instance that kept the cut state")]
    Start,
    /// The state has made more cuts than a start takes up
    /// ([`MOST_CUTS_AT_START`]): so many.
    #[error(
        "the cut state has made {0} cuts, and a start takes up one of at most \
         {MOST_CUTS_AT_START}"
    )]
    Count(u64),
}

impl RegionError {
    /// `refused`, of a region of `words` words, for a volume of `blocks`
    /// blocks.
    pub(super) fn of(refused: Refused, words: usize, blocks: u64) -> Self {
        match refused {
            Refused::Empty => Self::Empty,
            Refused::Version(version) => Self::Version(version),
            Refused::Blocks(found) => {
                Self::Shape(format!("{found} blocks, and the volume has {blocks}"))
            }
            Refused::Short(records) => Self::Shape(format!(
                "{words} words, too few for {blocks} blocks and {records} records"
            )),
            Refused::Identity => Self::Identity,
            Refused::Boot => Self::Boot,
            Refused::Start => Self::Start,
            Refused::Count(made) => Self::Count(made),
        }
    }
}
