//! The commands barred during a hold, the distribution's periodic scrub,
//! the scrub's pass-through and the agent's own scrub (M3.8, step 6; M3
//! notes, "M3.8: design note", item 1, point 7, from the ruling of
//! M3.8a, and N3's "Scrub").
//!
//! # The bar
//!
//! While the volume's daemon holds a write ([`crate::hold`]: its status
//! shows `cache_writes_held` above 0), the agent issues none of the
//! [`Barred`] commands on its pool: each takes the pool's config lock as
//! a writer, and one that waits for the hold's release blocks every new
//! I/O of the pool, local reads included, until the release (M3.8a).
//!
//! - **A person's** command through the agent (`skyzfs-agent zpool`;
//!   [`person`]) is refused with the reason ([`crate::hold::why_barred`])
//!   as [`Error::Held`], and nothing runs. Asked again once the hold has
//!   ended, it runs.
//! - **The agent's own**, its scrub ([`Agent::scrub_own`]), waits for
//!   the hold's end, looking at the status every [`HOLD_EVERY`], and
//!   says why once, as it begins to wait.
//! - **A status that cannot be read** (an error of reading it, or a file
//!   there that is not a status this agent reads) is taken as a hold:
//!   a held write cannot be ruled out. **No status** (no file, or one of
//!   a daemon before the holds) is no hold: no daemon that could hold
//!   one serves the volume.
//! - A restore's `zpool add` of its log device is barred during a hold
//!   of the clone's daemon the same way: the restore ends with the
//!   reason ([`crate::restore::run::Error::Barred`], exit 13) before its
//!   record says log-add, and what it made is undone. Its undo's `zpool
//!   labelclear` is not barred: not among M3.8a's commands, it takes no
//!   imported pool's config lock.
//! - The agent's reopen of a lost volume's pool ([`Zfs::reopen`],
//!   `engine::lost`) is not barred: the daemon that held is gone, the
//!   writes it held are failed with its device, and the reopen is how the
//!   pool learns it.
//! - The status is read just before the command: a hold that begins
//!   between the read and the command is not seen. The window is the
//!   time to read a small file and start `zpool`; closing it would need
//!   the daemon to refuse to begin a hold, which no ruling asks.
//!
//! # The periodic scrub
//!
//! Debian's and Ubuntu's `zfsutils-linux` scrub every pool once a month
//! from a cron job, unless the pool's root dataset sets
//! [`PERIODIC_SCRUB`] to [`PERIODIC_SCRUB_OFF`] (the M3 notes'
//! "Unverified", item 6: the property's name and value are from memory,
//! for the agent rig to pin). Such a scrub tells the daemon nothing, so
//! it reads through the cache, and it does not wait for a hold. At each
//! round of `run` with no write held ([`Agent::tend`]), for a pool on a
//! `cache` volume the agent records what the property was set to locally
//! ([`PERIODIC_SCRUB_WAS`], [`WAS_UNSET`] where it was not), first, then
//! sets it off, and sets it off again at each round where it finds it
//! otherwise while its record is there; for a pool on a `complete`
//! volume where its record is there (the volume promoted, or the pool
//! restored onto another volume), it restores the property as recorded,
//! then removes the record. A crash between the two writes leaves the
//! record, and the next round finishes. The agent's own scrub
//! (`run --scrub-every-s`) is the one that takes the periodic scrub's
//! place.
//!
//! # The scrub's pass-through
//!
//! N3: "While the agent says a scrub runs, a miss is passed through:
//! fetched, returned, not stored." The agent says it with the control
//! request `scrub running=yes|no` ([`Request::Scrub`]): `yes` before a
//! scrub it starts, its own or a person's, and at each round of `run`
//! with no write held, for a `cache` volume, what `zpool status` shows
//! ([`Zfs::scrubbing`]), so that a scrub's end, or one begun around the
//! agent, is told within a round. A refusal or no answer is said once
//! and is not an error: the scrub then reads through the cache. The
//! daemon's side is built from M3.8's step 6b (the control protocol's
//! docs); a daemon before it refuses the request `malformed`.
//!
//! **Told again** (the lead's ruling on step 6b): the daemon ends the
//! pass-through 90 s after the last `scrub running=yes`
//! (`skyzfs_local`'s `SCRUB_EXPIRES`), so that an agent that dies
//! mid-scrub leaves it on for 90 s at most. While a scrub the agent
//! told runs, it says `yes` again every [`SCRUB_TOLD_EVERY`] (30 s)
//! ([`Agent::keep_scrub_told`]): at the points where `run` asks whether
//! to go on and looks at the failure note ([`Agent::note_came`]),
//! within the engine's work and every quarter second while it waits for
//! a tick. At each, where no write is held, `zpool status` says whether
//! the scrub still runs, and once it has ended the agent says `no`,
//! once, and nothing more until a round tells `yes` again. During a
//! hold (or with a status that cannot be read) it says `yes` again
//! without asking ZFS, as a round tells nothing then. What such a word
//! could not tell is said once, at the next round's care. A single call
//! of the engine that takes longer than 60 s between two such points
//! (a large send, say) can let the daemon end the pass-through; the
//! next point tells `yes` again. A person's scrub through `skyzfs-agent
//! zpool` is told once, by that process: `run`'s next round finds it in
//! `zpool status` and keeps it told from then, and where that round is
//! more than 90 s away the daemon ends the pass-through in between.
//!
//! # The agent's own scrub
//!
//! `run --scrub-every-s S`: on a `cache` volume, at a round where no
//! scrub is under way and [`SCRUBBED`] is S or more in the past (or not
//! set, or ahead of the wall clock), the agent waits for any hold to
//! end, tells the daemon, starts `zpool scrub POOL`, then records the
//! time in [`SCRUBBED`], so that the period outlives a restart of `run`.
//! A crash between the scrub and the record scrubs again once that scrub
//! has ended.

use std::time::Duration;

use skyzfs_control::{Reply, Request};

use super::{Agent, Clock, Daemon, Error, Keep};
use crate::hold::{self, Shown};
use crate::zfs::{
    Barred, Zfs, PERIODIC_SCRUB, PERIODIC_SCRUB_OFF, PERIODIC_SCRUB_WAS, SCRUBBED, WAS_UNSET,
};

/// How often the agent's own barred command looks at the status again
/// while it waits for a hold to end.
pub const HOLD_EVERY: Duration = Duration::from_secs(1);

/// How often the agent says `scrub running=yes` again while a scrub it
/// told runs ([module docs](self), "The scrub's pass-through"): 30 s, a
/// third of the 90 s after which the daemon ends the pass-through with
/// no `yes` (`skyzfs_local`'s `SCRUB_EXPIRES`; the lead's ruling on
/// M3.8 step 6b), so that two told late or lost end nothing.
pub const SCRUB_TOLD_EVERY: Duration = Duration::from_secs(30);

/// Why a barred `command` on `pool` may not run now ([module
/// docs](self), "The bar"); `None` where it may.
fn barred_now<D: Daemon>(daemon: &mut D, command: Barred, pool: &str) -> Option<String> {
    hold::bar(daemon.status(), |held| {
        hold::why_barred(command, pool, held)
    })
}

/// Whether `zpool scrub ARGS` starts a scrub: none of its options stops
/// (`-s`) or pauses (`-p`) one.
pub fn starts_scrub(command: Barred, args: &[String]) -> bool {
    command == Barred::Scrub
        && !args.iter().any(|arg| {
            arg.strip_prefix('-')
                .is_some_and(|flags| !flags.starts_with('-') && flags.contains(['s', 'p']))
        })
}

/// Tell the daemon whether a scrub runs ([`Request::Scrub`]); why not,
/// where it did not take it.
fn tell<D: Daemon>(daemon: &mut D, running: bool) -> Result<(), String> {
    match daemon.ask(&Request::Scrub(running), &[]) {
        Ok(Reply::Scrub(now)) if now == running => Ok(()),
        Ok(Reply::Refused(code, text)) => Err(format!("refused {}: {text}", code.word())),
        Ok(other) => Err(format!("answered `{}`", other.line())),
        Err(e) => Err(e.to_string()),
    }
}

/// What is said where the daemon did not take a scrub's pass-through.
fn not_passed(pool: &str, why: &str) -> String {
    format!(
        "the daemon was not told that a scrub of {pool} runs ({why}): its misses are read \
         through the cache"
    )
}

/// A person's barred `zpool COMMAND ARGS` through the agent
/// (`skyzfs-agent zpool`; [module docs](self), "The bar"): refused with
/// the reason as [`Error::Held`] while the daemon holds a write, or its
/// status cannot be read, and nothing is run; otherwise, for a scrub
/// that starts, the daemon is told first ([module docs](self), "The
/// scrub's pass-through"), then the command runs. What to say where the
/// daemon did not take the pass-through.
pub fn person<Z: Zfs, D: Daemon>(
    zfs: &mut Z,
    daemon: &mut D,
    pool: &str,
    command: Barred,
    args: &[String],
) -> Result<Option<String>, Error> {
    if let Some(why) = barred_now(daemon, command, pool) {
        return Err(Error::Held(why));
    }
    let mut said = None;
    if starts_scrub(command, args) {
        if let Err(why) = tell(daemon, true) {
            said = Some(not_passed(pool, &why));
        }
    }
    zfs.barred(command, args)?;
    Ok(said)
}

/// What [`Agent::tend`] did to the periodic scrub's property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Periodic {
    /// Set off on a `cache` volume; what it was set to locally before
    /// (`None` where it was not), as recorded.
    Off {
        /// What it was, as [`PERIODIC_SCRUB_WAS`] records it.
        was: Option<String>,
    },
    /// Restored on a `complete` volume to what was recorded: set to it,
    /// or inherited (`None`).
    Restored {
        /// What it was set back to.
        to: Option<String>,
    },
}

/// What [`Agent::scrub_own`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scrubbed {
    /// The scrub was begun, after waiting this long for a hold to end
    /// (0 where none was on).
    Begun {
        /// How long it waited, in milliseconds.
        waited_ms: u64,
    },
    /// An end was asked, or the failure note had news, while it waited
    /// for a hold to end: nothing was begun. The next round asks again.
    Waiting,
    /// A scrub was under way once the wait was over: none was begun.
    Running,
}

/// What [`Agent::tend`] did at a round of `run`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tended {
    /// The status read; `None` where there is none, and then nothing was
    /// done.
    pub shown: Option<Shown>,
    /// What was done to the periodic scrub's property, where anything.
    pub periodic: Option<Periodic>,
    /// Whether a scrub was under way, as told to the daemon; `None`
    /// where nothing was told (a `complete` volume, or a write held).
    pub scrubbing: Option<bool>,
    /// The agent's own scrub, where it was due.
    pub scrubbed: Option<Scrubbed>,
}

/// What the agent keeps in this process of the scrub's pass-through:
/// the last reason the daemon did not take it, said once; when it last
/// told `yes`, where its last word was `yes`, on the clock that does
/// not step; and what a word told between rounds has to say, said at
/// the next round's care.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Tending {
    not_passed: Option<String>,
    told_yes_ms: Option<u64>,
    said: Vec<String>,
}

impl<Z: Zfs, D: Daemon, K: Keep, C: Clock> Agent<Z, D, K, C> {
    /// A round's care of the pool on its volume ([module docs](self)):
    /// with the daemon's status read, and no write held, the periodic
    /// scrub's property and the scrub's pass-through; and, on a `cache`
    /// volume where `every` is given and the agent's own scrub is due,
    /// that scrub ([`Agent::scrub_own`], which waits for a hold to end
    /// and asks `go` and the note while it waits). With no status,
    /// nothing. What is to be said goes to `say`, one line each, without
    /// its line feed. An error is one of reading the status or of ZFS.
    pub fn tend(
        &mut self,
        every: Option<Duration>,
        go: &mut dyn FnMut() -> bool,
        say: &mut dyn FnMut(&str),
    ) -> Result<Tended, Error> {
        let shown = self
            .daemon
            .status()
            .map_err(|e| Error::Daemon(format!("its status: {e}")))?;
        for line in std::mem::take(&mut self.tending.said) {
            say(&line);
        }
        let Some(shown) = shown else {
            return Ok(Tended::default());
        };
        let mut tended = Tended {
            shown: Some(shown),
            ..Tended::default()
        };
        if shown.held.is_none() {
            tended.periodic = self.periodic(shown.cache)?;
            if shown.cache {
                let scrubbing = self.zfs.scrubbing(&self.pool)?;
                self.tell_scrub(scrubbing, say);
                tended.scrubbing = Some(scrubbing);
            }
        }
        if let (true, Some(every)) = (shown.cache, every) {
            if tended.scrubbing != Some(true) && self.scrub_due(every)? {
                tended.scrubbed = Some(self.scrub_own(go, say)?);
            }
        }
        Ok(tended)
    }

    /// The periodic scrub's property, for a `cache` volume or not
    /// ([module docs](self), "The periodic scrub").
    fn periodic(&mut self, cache: bool) -> Result<Option<Periodic>, Error> {
        let pool = self.pool.clone();
        let was = self.zfs.local(&pool, PERIODIC_SCRUB_WAS)?;
        if cache {
            let now = self.zfs.local(&pool, PERIODIC_SCRUB)?;
            if now.as_deref() == Some(PERIODIC_SCRUB_OFF) && was.is_some() {
                return Ok(None);
            }
            let was = match was {
                Some(was) => was,
                None => {
                    let was = now.clone().unwrap_or_else(|| WAS_UNSET.to_string());
                    self.zfs.set_local(&pool, PERIODIC_SCRUB_WAS, Some(&was))?;
                    was
                }
            };
            if now.as_deref() != Some(PERIODIC_SCRUB_OFF) {
                self.zfs
                    .set_local(&pool, PERIODIC_SCRUB, Some(PERIODIC_SCRUB_OFF))?;
            }
            return Ok(Some(Periodic::Off {
                was: (was != WAS_UNSET).then_some(was),
            }));
        }
        let Some(was) = was else {
            return Ok(None);
        };
        let to = (was != WAS_UNSET).then_some(was);
        self.zfs.set_local(&pool, PERIODIC_SCRUB, to.as_deref())?;
        self.zfs.set_local(&pool, PERIODIC_SCRUB_WAS, None)?;
        Ok(Some(Periodic::Restored { to }))
    }

    /// Tell the daemon whether a scrub runs; a refusal said once while
    /// it stays the same ([module docs](self), "The scrub's
    /// pass-through").
    fn tell_scrub(&mut self, running: bool, say: &mut dyn FnMut(&str)) {
        self.tending.told_yes_ms = running.then(|| self.clock.mono_ms());
        match tell(&mut self.daemon, running) {
            Ok(()) => self.tending.not_passed = None,
            Err(why) => {
                if self.tending.not_passed.as_deref() != Some(why.as_str()) {
                    say(&not_passed(&self.pool, &why));
                    self.tending.not_passed = Some(why);
                }
            }
        }
    }

    /// Whether the agent has told the daemon that a scrub runs (`scrub
    /// running=yes`) and not `no` since, in this process: the scrub's
    /// pass-through as the agent last told it (`run`'s metrics, M4.1).
    pub fn scrub_told(&self) -> bool {
        self.tending.told_yes_ms.is_some()
    }

    /// Say `scrub running=yes` again where a scrub the agent told runs
    /// and [`SCRUB_TOLD_EVERY`] has passed since it last did, or `no`
    /// where it has ended ([module docs](self), "The scrub's
    /// pass-through", told again). Nothing where its last word was `no`
    /// or nothing. Where no write is held, `zpool status` says whether
    /// it still runs (an error of ZFS keeps `yes`: the round reports
    /// it); during a hold, or with a status that cannot be read, `yes`
    /// is said again without asking ZFS. What the daemon did not take is
    /// said at the next round's care ([`Agent::tend`]), once while it
    /// stays the same. Asked by [`Agent::note_came`].
    pub fn keep_scrub_told(&mut self) {
        let Some(told) = self.tending.told_yes_ms else {
            return;
        };
        if self.clock.mono_ms().saturating_sub(told) < super::ms(SCRUB_TOLD_EVERY) {
            return;
        }
        let running = match self.daemon.status() {
            Ok(Some(Shown { held: Some(_), .. })) | Err(_) => true,
            Ok(_) => self.zfs.scrubbing(&self.pool).unwrap_or(true),
        };
        let mut said = Vec::new();
        self.tell_scrub(running, &mut |line: &str| said.push(line.to_string()));
        self.tending.said.extend(said);
    }

    /// Whether the agent's own scrub is due: [`SCRUBBED`] not set, not a
    /// time, ahead of the wall clock, or `every` or more in the past.
    fn scrub_due(&mut self, every: Duration) -> Result<bool, Error> {
        let pool = self.pool.clone();
        let then = self.zfs.local(&pool, SCRUBBED)?;
        let now = self.clock.now_ms();
        let every = super::ms(every);
        Ok(match then.and_then(|t| t.parse::<u64>().ok()) {
            Some(then) => now < then || now - then >= every,
            None => true,
        })
    }

    /// The agent's own scrub ([module docs](self), "The agent's own
    /// scrub"): it waits while the bar holds, saying why once and asking
    /// `go` and the note every [`HOLD_EVERY`]; then, where no scrub is
    /// under way, tells the daemon, begins it and records its time.
    pub fn scrub_own(
        &mut self,
        go: &mut dyn FnMut() -> bool,
        say: &mut dyn FnMut(&str),
    ) -> Result<Scrubbed, Error> {
        let pool = self.pool.clone();
        let from = self.clock.mono_ms();
        let mut said = false;
        while let Some(why) = barred_now(&mut self.daemon, Barred::Scrub, &pool) {
            if !said {
                say(&format!(
                    "the agent's own scrub of {pool} waits for the hold's end: {why}"
                ));
                said = true;
            }
            if !go() || self.note_came() {
                return Ok(Scrubbed::Waiting);
            }
            self.clock.sleep(HOLD_EVERY);
        }
        let waited_ms = self.clock.mono_ms().saturating_sub(from);
        if self.zfs.scrubbing(&pool)? {
            return Ok(Scrubbed::Running);
        }
        self.tell_scrub(true, say);
        self.zfs
            .barred(Barred::Scrub, std::slice::from_ref(&pool))?;
        let now = self.clock.now_ms().to_string();
        self.zfs.set_local(&pool, SCRUBBED, Some(&now))?;
        Ok(Scrubbed::Begun { waited_ms })
    }
}

#[cfg(test)]
mod tests;
