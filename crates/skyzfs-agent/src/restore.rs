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
//!                      [KEY]
//! skyzfs-agent browse  (the same, without --log)
//! ```
//!
//! `KEY` (M4.5f9) is the source's passphrase source, `--slot` and the KDF
//! lock's options, or `--plain` ([`crate::keys`]). The agent opens
//! nothing with it: each `skyzfsd clone`, `serve` and `delete --clone`
//! it runs, its undo's too, is given it, never in an argument or an
//! environment. A source on standard input or in the environment is
//! read before anything is looked at; a source refused is exit 2 with
//! nothing made. The undo of a run cut off runs `delete --clone` in the
//! next run's process, with that run's `KEY`: the record names no
//! secret.
//!
//! What each checks before it makes anything is in [`command`]; the
//! steps are [`run`]'s, on the machine through [`system`]. In `WORK`, a
//! restore leaves: `vol` (the clone's cache volume, made by `skyzfsd
//! clone`, served by the `skyzfsd serve` the restore started and left
//! running), `manifest`, `config` (the GUID tool's), `dev` (one link to
//! the clone's device, the import's only search place), `serve.out`,
//! `serve.err` and `serve.pid`; and the cleanup record `restore` with
//! its lock `restore.lock` ([`undo`]).
//!
//! # The record and the undo
//!
//! Before it makes anything, a restore or a browse writes the record
//! of what it will make in `WORK`, and moves it on once `skyzfsd clone`
//! has made the clone, before the log device is added and before the
//! mount step ([`undo`]). A run that ends with an error is undone at
//! once by its record: the pool exported, the log device's labels of
//! the pool cleared, the clone's server stopped, `WORK` emptied and,
//! where the record says the run made it, the clone deleted in object
//! storage (`skyzfsd delete --clone`). One that is killed before its
//! mount step is undone by the next restore or browse given the same
//! `WORK`, which then starts anew. One that reached its mount step is
//! never undone: the next run into that `WORK` is refused with what a
//! person does (the lead's ruling on Q2 of M3.5b's plan, which replaces
//! M3.5's reading that a kill at any point was left for a person).
//!
//! Conservative reading, the design being silent: the record of a
//! restore or a browse that is done stays in `WORK` with its state
//! [`undo::State::Done`]. So a second run into the `WORK` of one that is
//! done, or of one still served, is refused and touches nothing, as it
//! was in M3.5 by the files `WORK` held.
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
//! - The undo's lines ([`undo::undo`], [`undo::before`]): `undo found
//!   KIND STATE` (a record of a run cut off, found at the start), `undo
//!   unmount SOURCE PLACE`, `undo export POOL`, `undo labelclear
//!   DEVICE`, `undo serve N PID...`, `undo work N NAME...`, `undo clone
//!   deleted|gone` (only where the record says the run made the
//!   clone), `undo record`; `undo kept` where the test hook
//!   `--keep-on-failure` keeps what a failed run made.
//!
//! On standard error, at the end: a restore that is done says where its
//! device comes from and what a reboot needs; a browse that is done,
//! how to end it; one that is not done, `refused: ...`, `error: ...` or
//! the reason of a bar (below), then `nothing was made`, `what the KIND made is undone: ...` or
//! `what it made is left: ...` with how to clean it up by hand.
//!
//! # Exit codes
//!
//! 0 done; 1 an error; 2 the command line; 5 refused (a premise, or a
//! refusal of a step: the snapshot, its manifest, the clone's labels at
//! the cut's group, a hold that keeps a member, the clone's device a
//! leaf of an imported pool); 13 barred during a hold (M3.8, step 6):
//! the clone's daemon holds a write, or its status cannot be read, so
//! the restore issued no `zpool add` ([`run`]: before its record says
//! log-add, so the undo that follows clears no label, and what it made
//! is undone as after any other error). The undo's `zpool labelclear`
//! is not barred: it is not among M3.8a's commands, and it takes no
//! imported pool's config lock. 2 a passphrase source refused (not set,
//! more than 4096 bytes, empty), before anything is made. 19 and 20
//! (M4.5f9) are `skyzfsd`'s, of a `clone`, `serve` or `delete --clone`,
//! passed through with their meanings ([`command::exit_of`]): 19 the
//! passphrase does not open the clone or its source, or its header is
//! damaged; 20 the refs refused by a `refs.mark` (see `skyzfsd
//! accept-refs`). What the run made is undone as after any other error.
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
//! - both: `--kill-at POINT`. At the point, the line `skyzfs-agent: test
//!   hook --kill-at: killed at POINT` on standard error, then `SIGKILL`
//!   to the agent itself. The points: `record:begun`, `record:cloned`,
//!   `record:log-add` and `record:done` (right after the record of that state is
//!   synced), `step:NAME` (right after the step's line), and
//!   `undo:unmount`, `undo:export`, `undo:labelclear`, `undo:serve`,
//!   `undo:work`, `undo:delete` and `undo:record` (right after that step
//!   of an undo, at a failure's or at the next run's).
//! - both: `--keep-on-failure`: a run that ends with an error leaves
//!   what it made and its record (`undo kept`), for the rig to look at.
//! - both: `--undo-done`: a record that says `done`, found at the start,
//!   is undone as a `begun`, `cloned` or `log-add` one is, and not refused. The
//!   kill rig's control for a run killed after its `done` record.

pub mod command;
pub mod labels;
pub mod plan;
pub mod run;
pub mod system;
pub mod tool;
pub mod undo;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod undo_tests;
