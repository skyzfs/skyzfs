//! The encryption's options of `restore`, `browse` and `rebase`, and what
//! the agent hands each `skyzfsd` it runs (M4.5f9; the daemon plan,
//! `docs/skyzfs-m4-encryption-daemon-plan.md`, §1.9 and Q13).
//!
//! The agent runs no KDF and opens no volume: its children do. It takes
//! the daemon's options, under the daemon's names ([`OPTIONS`]):
//!
//! ```text
//! [--passphrase-file PATH | --passphrase-env NAME | --passphrase-stdin
//!  | --recovery-key-file PATH | --plain]
//! [--slot N] [--kdf-lock-dir DIR] [--kdf-lock-wait-s N]
//! ```
//!
//! At most one source, or `--plain`; `--slot` (0 to 7), `--kdf-lock-dir`
//! and `--kdf-lock-wait-s` (1 to 3600) only with a source; each a usage
//! error (exit 2) otherwise. One of a source and `--plain` is required:
//! with neither, the command is a usage error (exit 2, [`NEITHER`], step
//! f10 of the plan), before anything is read or any child is run.
//!
//! # What each child gets
//!
//! Every child that opens the volume, the clone or its source (`skyzfsd
//! clone`, `serve` and `delete --clone` of a restore or a browse, and of
//! its undo; `skyzfsd rebase`), is given [`Keys::child_words`]:
//!
//! | The agent's | The child's |
//! |---|---|
//! | `--passphrase-file PATH` | `--passphrase-file PATH`, the path as given: the agent does not read the file |
//! | `--recovery-key-file PATH` | `--recovery-key-file PATH`, the same |
//! | `--passphrase-stdin`, `--passphrase-env NAME` | `--passphrase-stdin`, and the passphrase on a pipe to its standard input, closed after it |
//! | `--slot N`, `--kdf-lock-dir DIR`, `--kdf-lock-wait-s N` | the same |
//! | `--plain` | nothing: no `skyzfsd` command takes `--plain` (`clone`'s encryption follows its source's, `serve` and `rebase` read `remote`, `delete --clone` its clone's) |
//!
//! A standard input or environment source is read once, by the daemon's
//! own reader ([`skyzfs_keys::read`]: its limit of 4096 bytes, one
//! trailing newline stripped, an empty passphrase refused, exit 2), before
//! anything else is done. What is piped is that passphrase with one
//! newline added where it ends with one ([`piped`]), so that the child's
//! own strip gives it back byte for byte. It is kept on a page of its own
//! ([`skyzfs_crypt::Secret`]) for the run, since a restore's undo may run
//! `delete --clone` after its `serve`.
//!
//! **No passphrase is in any child's arguments or environment**, and an
//! environment source's variable is removed from the environment of
//! every child the process starts, `skyzfsd` or not (`zpool`, `zfs`,
//! `mount`, `umount`): once read, its name is withheld for the process
//! ([`crate::host::withhold`]), and every command the host starts, and
//! the restore's serve, is run with `env_remove` of it; a `skyzfsd`
//! child is also given it by [`Keyed::withheld`]. The agent's own `/proc/<pid>/environ` keeps it,
//! which is why that source is weak (the encryption note's Q4).
//!
//! The agent never runs `skyzfs-nodeb` or `skyzfsd demote`: neither is
//! among its children.

use std::ffi::{OsStr, OsString};

use skyzfs_crypt::Secret;
use skyzfs_keys::{Source, SourceError};

/// The options this module takes, without their `--`: the sources, then
/// `--plain`, then the options that go with a source.
pub const OPTIONS: [&str; 8] = [
    "passphrase-file",
    "passphrase-env",
    "passphrase-stdin",
    "recovery-key-file",
    "plain",
    "slot",
    "kdf-lock-dir",
    "kdf-lock-wait-s",
];

/// The words of `restore`, `browse` or `rebase` given neither a
/// passphrase source nor `--plain` (step f10): a usage error.
pub const NEITHER: &str = "give a passphrase source (--passphrase-file PATH, --passphrase-env \
                           NAME, --passphrase-stdin or --recovery-key-file PATH) for an \
                           encrypted volume, or --plain for a plain one: a command with neither \
                           is refused, and nothing was read or run";

/// A passphrase source, as named on the command line: nothing is read
/// when it is parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySource {
    /// `--passphrase-file PATH`.
    File(String),
    /// `--passphrase-env NAME`.
    Env(String),
    /// `--passphrase-stdin`.
    Stdin,
    /// `--recovery-key-file PATH`.
    Recovery(String),
}

/// The encryption's options of `restore`, `browse` or `rebase`, as
/// given ([module docs](self)).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keys {
    /// The source, if one is given.
    pub source: Option<KeySource>,
    /// `--plain`.
    pub plain: bool,
    /// `--slot N` (0 to 7).
    pub slot: Option<u8>,
    /// `--kdf-lock-dir DIR`.
    pub lock_dir: Option<String>,
    /// `--kdf-lock-wait-s N` (1 to 3600).
    pub lock_wait_s: Option<u64>,
}

impl Keys {
    /// The options `given` takes of this module's, in the order of
    /// [`OPTIONS`]: each `(key, value)`, `None` the value of a flag. A
    /// usage error in words for a person where they do not go together.
    pub fn parse(given: &[(&str, Option<&str>)]) -> Result<Keys, String> {
        let value = |key: &str| -> Result<Option<String>, String> {
            match given.iter().find(|(k, _)| *k == key) {
                None => Ok(None),
                Some((_, Some(v))) if !v.is_empty() => Ok(Some(v.to_string())),
                Some(_) => Err(format!("--{key} needs a value")),
            }
        };
        let flag = |key: &str| given.iter().any(|(k, _)| *k == key);
        let mut sources = Vec::new();
        if let Some(path) = value("passphrase-file")? {
            sources.push(("--passphrase-file", KeySource::File(path)));
        }
        if let Some(name) = value("passphrase-env")? {
            if name.contains('=') || name.contains('\0') {
                return Err(format!(
                    "--passphrase-env: {name:?} is not the name of an environment variable"
                ));
            }
            sources.push(("--passphrase-env", KeySource::Env(name)));
        }
        if flag("passphrase-stdin") {
            sources.push(("--passphrase-stdin", KeySource::Stdin));
        }
        if let Some(path) = value("recovery-key-file")? {
            sources.push(("--recovery-key-file", KeySource::Recovery(path)));
        }
        if let [(one, _), (other, _), ..] = &sources[..] {
            return Err(format!("{one} and {other}: give one passphrase source"));
        }
        let plain = flag("plain");
        if let (true, [(one, _)]) = (plain, &sources[..]) {
            return Err(format!(
                "--plain and {one}: give a passphrase source for an encrypted volume, or \
                 --plain for a plain one, not both"
            ));
        }
        let source = sources.pop().map(|(_, source)| source);
        if source.is_none() {
            for key in ["slot", "kdf-lock-dir", "kdf-lock-wait-s"] {
                if given.iter().any(|(k, _)| *k == key) {
                    return Err(format!(
                        "--{key} only with a passphrase source (--passphrase-file, \
                         --passphrase-env, --passphrase-stdin or --recovery-key-file)"
                    ));
                }
            }
            if !plain {
                return Err(NEITHER.into());
            }
        }
        let slot = match value("slot")? {
            None => None,
            Some(n) => match n.parse::<u8>() {
                Ok(slot) if slot <= 7 && !n.starts_with('+') => Some(slot),
                _ => return Err(format!("--slot: {n:?} is not a slot's position, 0 to 7")),
            },
        };
        let lock_wait_s = match value("kdf-lock-wait-s")? {
            None => None,
            Some(n) => {
                let (min, max) = (skyzfs_keys::WAIT_S_MIN, skyzfs_keys::WAIT_S_MAX);
                match n.parse::<u64>() {
                    Ok(s) if (min..=max).contains(&s) && !n.starts_with('+') => Some(s),
                    _ => {
                        return Err(format!(
                            "--kdf-lock-wait-s: {n:?} is not a whole number of seconds from \
                             {min} to {max}"
                        ))
                    }
                }
            }
        };
        Ok(Keys {
            source,
            plain,
            slot,
            lock_dir: value("kdf-lock-dir")?,
            lock_wait_s,
        })
    }

    /// The words each child that takes the key is given ([module
    /// docs](self)): never a passphrase.
    pub fn child_words(&self) -> Vec<String> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        let mut words: Vec<String> = match source {
            KeySource::File(path) => vec!["--passphrase-file".into(), path.clone()],
            KeySource::Recovery(path) => vec!["--recovery-key-file".into(), path.clone()],
            KeySource::Env(_) | KeySource::Stdin => vec!["--passphrase-stdin".into()],
        };
        self.push_with_source(&mut words);
        words
    }

    /// The agent's own options as given, for a command it prints for a
    /// person to run (the dry run's `approve` line): never a passphrase.
    pub fn agent_words(&self) -> Vec<String> {
        let mut words: Vec<String> = match &self.source {
            None if self.plain => vec!["--plain".into()],
            None => Vec::new(),
            Some(KeySource::File(path)) => vec!["--passphrase-file".into(), path.clone()],
            Some(KeySource::Recovery(path)) => vec!["--recovery-key-file".into(), path.clone()],
            Some(KeySource::Env(name)) => vec!["--passphrase-env".into(), name.clone()],
            Some(KeySource::Stdin) => vec!["--passphrase-stdin".into()],
        };
        self.push_with_source(&mut words);
        words
    }

    /// `--slot`, `--kdf-lock-dir` and `--kdf-lock-wait-s` where given.
    fn push_with_source(&self, words: &mut Vec<String>) {
        if let Some(slot) = self.slot {
            words.extend(["--slot".into(), slot.to_string()]);
        }
        if let Some(dir) = &self.lock_dir {
            words.extend(["--kdf-lock-dir".into(), dir.clone()]);
        }
        if let Some(s) = self.lock_wait_s {
            words.extend(["--kdf-lock-wait-s".into(), s.to_string()]);
        }
    }

    /// What the children are handed ([`Keyed`]): a standard input or
    /// environment source read once, by the daemon's reader; a file or
    /// recovery key file source not read at all. A source refused (too
    /// long, not set, empty) is a usage error, exit 2, before anything
    /// else is done.
    pub fn read(&self) -> Result<Keyed, SourceError> {
        let words = self.child_words();
        let (piped, withheld) = match &self.source {
            None | Some(KeySource::File(_)) | Some(KeySource::Recovery(_)) => (None, None),
            Some(KeySource::Stdin) => (Some(read_piped(&Source::Stdin)?), None),
            Some(KeySource::Env(name)) => {
                let name = OsString::from(name);
                let bytes = read_piped(&Source::Env(name.clone()))?;
                // Withheld from every child of this process, not only
                // those that take the key (§1.9; the review of #363).
                crate::host::withhold(&name);
                (Some(bytes), Some(name))
            }
        };
        Ok(Keyed {
            words,
            piped,
            withheld,
        })
    }
}

/// The passphrase `source` gives, as it is piped ([`piped`]).
fn read_piped(source: &Source) -> Result<Secret, SourceError> {
    let read = skyzfs_keys::read(source)?;
    piped(read.passphrase().as_bytes()).ok_or_else(|| SourceError::Io {
        what: "the passphrase's pipe".into(),
        why: "a copy past its buffer".into(),
    })
}

/// The bytes piped to a child for the passphrase `p`: `p`, and one
/// newline where `p` ends with one. The child strips one trailing
/// newline (and a carriage return before it) as the agent did, so it
/// reads `p` again byte for byte: a `p` that ends with a carriage return
/// is piped as it is, and one that ends with a newline keeps it. `None`
/// only where the page could not take the bytes.
pub fn piped(p: &[u8]) -> Option<Secret> {
    let extra = usize::from(p.last() == Some(&b'\n'));
    let n = p.len().checked_add(extra)?;
    let mut bytes = Secret::with_capacity(n);
    let spare = bytes.spare_mut();
    spare.get_mut(..p.len())?.copy_from_slice(p);
    if extra == 1 {
        *spare.get_mut(p.len())? = b'\n';
    }
    bytes.mark_filled(n).then_some(bytes)
}

/// What the agent hands each child that takes the key ([module
/// docs](self)). Its `Debug` shows nothing of the passphrase.
pub struct Keyed {
    words: Vec<String>,
    piped: Option<Secret>,
    withheld: Option<OsString>,
}

impl Keyed {
    /// A plain run: no words, nothing piped, nothing withheld.
    pub fn plain() -> Keyed {
        Keyed {
            words: Vec::new(),
            piped: None,
            withheld: None,
        }
    }

    /// The child's words after its own ([`Keys::child_words`]).
    pub fn words(&self) -> &[String] {
        &self.words
    }

    /// The bytes on the child's standard input: the passphrase piped, or
    /// none.
    pub fn stdin(&self) -> &[u8] {
        self.piped.as_ref().map_or(&[][..], Secret::as_bytes)
    }

    /// The environment variable removed from the child's environment: an
    /// environment source's name.
    pub fn withheld(&self) -> Option<&OsStr> {
        if plant::planted(plant::Plant::EnvToChild) {
            return None;
        }
        self.withheld.as_deref()
    }

    /// The words, the bytes piped and the variable withheld, as given: for
    /// the tests of the adapters that hand them on.
    #[cfg(test)]
    pub(crate) fn given(words: &[&str], piped: &[u8], withheld: Option<&str>) -> Keyed {
        Keyed {
            words: words.iter().map(|w| w.to_string()).collect(),
            piped: (!piped.is_empty()).then(|| Secret::from_slice(piped)),
            withheld: withheld.map(OsString::from),
        }
    }
}

impl Default for Keyed {
    fn default() -> Self {
        Keyed::plain()
    }
}

impl std::fmt::Debug for Keyed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keyed")
            .field("words", &self.words)
            .field("piped", &self.piped.is_some())
            .field("withheld", &self.withheld)
            .finish()
    }
}

/// The plants of this step (the plan's §5.2), each caught by a named
/// test (`tests::plants`). Only a test build has them.
///
/// - P16 `env-to-child`: an environment source's variable removed from
///   no child's environment, which so inherits the passphrase; D-T10
///   catches it at the first `skyzfsd` child.
/// - P17 `env-to-other-child` (this step's own, after the review of
///   #363): the variable removed from the `skyzfsd` children only, as
///   first built; every other child (`zpool`, `zfs`, `mount`, `umount`)
///   inherits it. D-T10's look at those children catches it.
pub(crate) mod plant {
    /// A plant of this step.
    #[cfg_attr(not(test), allow(dead_code))]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Plant {
        /// P16 `env-to-child`.
        EnvToChild,
        /// P17 `env-to-other-child`.
        EnvToOtherChild,
    }

    #[cfg(test)]
    thread_local! {
        static PLANTED: std::cell::Cell<Option<Plant>> = const { std::cell::Cell::new(None) };
    }

    /// Whether `plant` is set on this thread.
    #[cfg(test)]
    pub(crate) fn planted(plant: Plant) -> bool {
        PLANTED.with(|p| p.get() == Some(plant))
    }

    /// Never, outside this crate's tests.
    #[cfg(not(test))]
    pub(crate) const fn planted(_: Plant) -> bool {
        false
    }

    /// `plant` set on this thread until the guard is dropped.
    #[cfg(test)]
    pub(crate) fn plant(plant: Plant) -> Planted {
        PLANTED.with(|p| p.set(Some(plant)));
        Planted
    }

    /// A plant set; unset on drop.
    #[cfg(test)]
    pub(crate) struct Planted;

    #[cfg(test)]
    impl Drop for Planted {
        fn drop(&mut self) {
            PLANTED.with(|p| p.set(None));
        }
    }
}

#[cfg(test)]
mod tests;
