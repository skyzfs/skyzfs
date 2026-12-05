//! The restore and the browse of a published snapshot (work package
//! M3.5; design §5.4, "Restore and clone"): on any node, the snapshot
//! `snap/t` of a volume becomes a pool of its own, at its datasets,
//! names and properties of *t* ([`plan`]), or is shown read-only.
//!
//! The clone's GUIDs are changed offline before the kernel sees it, by
//! the GUID tool (`contrib/skyzfs-reguid`) in the private mount, PID,
//! network and IPC namespaces that `skyzfs-reguid-launch` makes, with no
//! capability (design §5.4's isolation of the tool), from a configuration written from the clone's labels
//! ([`labels`]); what the tool printed is read strictly ([`tool`]).
//!
//! # The commands
//!
//! ```text
//! skyzfs-agent restore --endpoint URL --bucket B --source SRC --snapshot T --clone NAME
//!                      --pool POOL --altroot ALT --work WORK --log LOG
//!                      --launcher PATH --reguid PATH [--skyzfsd PATH] [--run-dir RUN]
//! skyzfs-agent browse  (the same, without --log)
//! ```
//!
//! What each checks before it makes anything is in [`command`]; the
//! steps are [`run`]'s, on the machine through [`system`]. In `WORK`, a
//! restore leaves: `vol` (the clone's cache volume, made by `skyzfsd
//! clone`, served by the `skyzfsd serve` the restore started and left
//! running), `manifest`, `config` (the GUID tool's), `dev` (one link to
//! the clone's device, the import's only search place), `serve.out`,
//! `serve.err` and `serve.pid`.
//!
//! # The output
//!
//! On standard output, one line each, in order:
//!
//! - `step NAME START END` when a step is done: `START` and `END` in
//!   ns on `CLOCK_MONOTONIC`. A restore's steps: resolve, clone,
//!   rewrite, import, log, holds, members, aside, destroys, renames,
//!   properties, rollback, mount; a browse's: resolve, clone, rewrite,
//!   import, mount. A step left out by `--skip` prints no line.
//! - `fact KEY VALUE...`: what a step found or did, each value one word
//!   (white space inside one is `_`, an empty one `-`). The keys and
//!   their values are [`run`]'s; among them `logs_removed N GUID...`,
//!   `members N moved K FROM:TO...`, `members_missing N NAME...`,
//!   `mounted_early N SOURCE=WHERE...` (what was mounted at a point
//!   before the mount step, and the first point it was seen at),
//!   `space_none N` (the limits the members step set to `none`: the
//!   four space limits and the two count limits, local or received),
//!   `limits_received N` (the members' limits that have a received
//!   value), `rolled_back N`, `free_wait NS` (how long the wait for the
//!   pool's frees took, in ns), `space_set N` (the manifest's limits
//!   set after the frees), `limits_returned N` (the received ones
//!   returned with `zfs inherit -S`) and `mounted N by_canmount A
//!   explicit B`. At the mount step of a restore and of a browse,
//!   `places_received N NAME...`: the members whose dataset has a
//!   received `mountpoint` in force, by manifest name (a local value in
//!   the manifest still comes first; [`plan::member_places`],
//!   [`plan::in_force`]), and `canmount_received N NAME:VALUE...`: the
//!   members the manifest has no local `canmount` for and whose dataset
//!   has a received one in force, which they keep
//!   ([`plan::effective_canmount`]). Of a restore, only under `--skip`,
//!   `places_differ N NAME:PLACE:ZFS...`: the members that would be
//!   mounted and that ZFS mounts elsewhere than their place. Without
//!   `--skip` that ends the restore with an error before any mount.
//! - `paused POINT` and `resumed POINT` (the test hook's pause, below).
//!
//! On standard error, at the end: a restore that is done says where its
//! device comes from and what a reboot needs; a browse that is done,
//! how to end it; one that is not done, `refused: ...` or `error: ...`
//! and how to clean up what it left.
//!
//! # Exit codes
//!
//! 0 done; 1 an error; 2 the command line; 5 refused (a premise, or a
//! refusal of a step: the snapshot, its manifest, the clone's labels at
//! the cut's group, a hold that keeps a member, the clone's device a
//! leaf of an imported pool).
//!
//! # Test hooks
//!
//! In a build of `skyzfs-agent-cli` with the feature `test-hooks`; one
//! without refuses them as a usage error:
//!
//! - restore: `--skip STEP[,STEP...]` of destroys, renames, properties
//!   and rollback; `--mount-early` (the pool's root mounted right after
//!   the import); `--unguarded` (no `canmount=off` at the members step
//!   and no `-u` on the sets). Each is a fault the rig's check catches.
//! - browse: `--head` (the live datasets mounted, not their `@t`).
//! - both: `--pause-at POINT[,POINT...] --pause-file FILE`. At each
//!   point, `paused POINT` is printed and the run waits until `FILE` is
//!   there; it removes `FILE`, prints `resumed POINT` and goes on. The
//!   points are the looks before the mount step: the step names import
//!   to rollback, inside the members step `set:PROP:DATASET` after each
//!   limit set to `none`, inside the properties step
//!   `set:PROP:DATASET` and `inherit:PROP:DATASET` after each change,
//!   and inside the rollback step `space:PROP:DATASET` after each limit
//!   set or returned (design §5.4: nothing is mounted before the mount
//!   step; the rig looks while paused). The wait has no limit.

pub mod command;
pub mod labels;
pub mod plan;
pub mod run;
pub mod system;
pub mod tool;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;
