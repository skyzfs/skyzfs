//! The test build's read held in the store: `skyzfsd serve
//! --hold-read-in-store SECONDS:OFFSET`, for the rig's course of a
//! forced stop (exit 11).
//!
//! The first read that covers the byte asked for is taken, counted in
//! flight, and not executed for the time asked for. To the pump it is a
//! request the store holds, as a `cache` volume's read waits for
//! storage that is away. Every other request goes on.
//!
//! Unlike `--hold-one-request`, which keeps back the answer in a queue
//! around the kernel's queue and lets it go when a stop is asked, the
//! store does not know of a stop: an orderly stop waits for this read
//! until its limit (`--stop-limit-s`) and then ends as forced. The read
//! is then left unanswered, as after a kill, and the kernel hands it to
//! the next server.
//!
//! The read goes on when its time has passed, at the next poll: a
//! thread of its own wakes the queue then. It goes on at once once the
//! volume has failed, and fails with it: a failed volume holds no
//! request. It is executed then as if it had just come, with no wait
//! for a write that overlaps it and came after it. Nothing in the
//! course writes there; elsewhere that is the freedom of two requests
//! in flight at once that overlap.
//!
//! In a default build none of this exists.

use std::time::{Duration, Instant};

use skyzfs_blk::{Op, RequestId};

use super::InPlace;
use crate::io::Dir;

/// What is told when the read begins to be held: its offset and
/// length.
pub type OnHold = Box<dyn FnMut(u64, u64) + Send>;

/// The read to hold, and where it is.
#[derive(Default)]
pub(super) enum HoldRead {
    /// None is asked for.
    #[default]
    Off,
    /// Hold the first read that covers `byte` for `time`.
    Armed {
        byte: u64,
        time: Duration,
        told: Option<OnHold>,
    },
    /// The read is held until `until`.
    Holding {
        until: Instant,
        id: RequestId,
        op: Op,
    },
    /// It has gone on: nothing more is held.
    Done,
}

impl<D: Dir> InPlace<D> {
    /// Hold the first read that covers `byte` for `time`, telling
    /// `told` when it begins: see the module documentation of `inplace::hold`.
    pub fn hold_one_read(&mut self, byte: u64, time: Duration, told: Option<OnHold>) {
        self.hold = HoldRead::Armed { byte, time, told };
    }

    /// Whether a read is held now.
    pub fn holds_a_read(&self) -> bool {
        matches!(self.hold, HoldRead::Holding { .. })
    }

    /// The request back, unless it is the read to hold, which is taken.
    pub(super) fn hold_read(&mut self, id: RequestId, op: Op) -> Option<Op> {
        let HoldRead::Armed { byte, .. } = &self.hold else {
            return Some(op);
        };
        let covers = match &op {
            Op::Read { offset, buf } => {
                (*offset..offset.saturating_add(buf.len() as u64)).contains(byte)
            }
            _ => false,
        };
        if !covers {
            return Some(op);
        }
        let HoldRead::Armed { time, told, .. } = std::mem::take(&mut self.hold) else {
            return Some(op);
        };
        if let (Some(mut told), Op::Read { offset, buf }) = (told, &op) {
            told(*offset, buf.len() as u64);
        }
        let wake = self.wake.clone();
        // Without the thread the read goes on at the next poll that
        // something else brings.
        let _ = std::thread::Builder::new()
            .name("held-read".into())
            .spawn(move || {
                std::thread::sleep(time);
                if let Some(wake) = wake {
                    wake();
                }
            });
        self.hold = HoldRead::Holding {
            until: Instant::now() + time,
            id,
            op,
        };
        None
    }

    /// The held read goes on if its time has passed or the volume has
    /// failed.
    pub(super) fn release_held_read(&mut self) {
        let due = match &self.hold {
            HoldRead::Holding { until, .. } => self.failed || Instant::now() >= *until,
            _ => false,
        };
        if !due {
            return;
        }
        if let HoldRead::Holding { id, op, .. } = std::mem::replace(&mut self.hold, HoldRead::Done)
        {
            self.execute(id, op);
        }
    }
}
