//! The `skyzfsd` binary. See the library's documentation.

#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use skyzfs_ublk::lifecycle::Control;
use skyzfsd::cli::{self, Command, Exit};
use skyzfsd::commands::{self, Now, Output};

/// The kernel's control interface, opened when it is first asked
/// something: `status` and `detach` of a volume with nothing attached
/// in this boot do not need the driver, and work before it is loaded.
fn kernel() -> impl Control {
    commands::Lazy::new(|| -> std::io::Result<Box<dyn Control>> {
        #[cfg(target_os = "linux")]
        {
            Ok(Box::new(skyzfs_ublk_sys::control::Kernel::new()?))
        }
        #[cfg(not(target_os = "linux"))]
        Err(std::io::Error::other(
            "ublk is a Linux driver: nothing to ask on this system",
        ))
    })
}

fn run(command: &Command) -> Output {
    let failed = |why: String| Output {
        exit: Exit::Error,
        out: String::new(),
        err: format!("skyzfsd: {why}\n"),
    };
    match command {
        Command::Help => Output {
            exit: Exit::Done,
            out: format!("{}\n", cli::help()),
            err: String::new(),
        },
        Command::Status(volume) => match Now::read() {
            Ok(now) => commands::status(volume, &mut kernel(), &now),
            Err(e) => failed(format!("reading the boot id and the uptime: {e}")),
        },
        Command::Detach(detach) => match Now::read() {
            Ok(now) => commands::detach(
                &detach.volume,
                detach.async_delete_asserted,
                &mut kernel(),
                now.boot,
            ),
            Err(e) => failed(format!("reading the boot id: {e}")),
        },
        Command::Rebase(rebasing) => match Now::read() {
            Ok(now) => skyzfsd::rebase::rebase(
                rebasing,
                skyzfsd::rebase::Run {
                    control: &mut kernel(),
                    boot: now.boot,
                    storage: &mut skyzfsd::rebase::InStorage::default(),
                    // An encrypted volume unlocks with the real KDF
                    // (M4.5f step f7).
                    keys: skyzfsd::keyed::KeyRun {
                        steps: &mut skyzfsd::start::OwnSteps,
                        kdf: &skyzfs_crypt::Argon2id,
                    },
                    // Where it cannot be read, the volume file's.
                    dirty_data_max: skyzfsd::bound::read_dirty_data_max(Path::new(
                        skyzfsd::bound::DIRTY_DATA_MAX,
                    ))
                    .ok(),
                    batch_bytes: skyzfs_local::inplace::rebase::keep::KEEP_BATCH,
                    say: &mut |line: &str| skyzfsd::to_stderr(&format!("{line}\n")),
                    reached: &mut skyzfsd::rebase::reached(rebasing.kill_at),
                },
            ),
            Err(e) => failed(format!("reading the boot id: {e}")),
        },
        Command::Demote(demoting) => match Now::read() {
            Ok(now) => skyzfsd::demote::demote(
                demoting,
                &mut kernel(),
                now.boot,
                &mut skyzfsd::keyed::KeyRun {
                    steps: &mut skyzfsd::start::OwnSteps,
                    kdf: &skyzfs_crypt::Argon2id,
                },
                skyzfsd::rebase::look_keyed_within,
                &mut skyzfsd::demote::reached(demoting.kill_at),
            ),
            Err(e) => failed(format!("reading the boot id: {e}")),
        },
        Command::Clone(cloning) => {
            let id = match random_id() {
                Ok(id) => id,
                Err(why) => return failed(why),
            };
            // A clone is made in object storage first, then here (M3.2);
            // a clone of an encrypted source unlocks the source's sb/0
            // with the real KDF, outside the place's limit (M4.5f f7).
            let boot = Now::read().ok().map(|now| now.boot);
            let mut keys = skyzfsd::keyed::KeyRun {
                steps: &mut skyzfsd::start::OwnSteps,
                kdf: &skyzfs_crypt::Argon2id,
            };
            commands::clone_keyed(
                cloning,
                id,
                boot,
                &mut keys,
                |remote, source, placing, key| {
                    skyzfsd::clone::place_within(remote, source, placing, key, cloning.kill_at)
                },
            )
        }
        Command::Delete(deleting) => commands::delete_clone_keyed(
            deleting,
            &mut skyzfsd::keyed::KeyRun {
                steps: &mut skyzfsd::start::OwnSteps,
                kdf: &skyzfs_crypt::Argon2id,
            },
            |remote, source, key| {
                skyzfsd::clone::delete::delete_within(remote, source, key, deleting.kill_at)
            },
        ),
        Command::Create(create) => {
            let id = match random_id() {
                Ok(id) => id,
                Err(why) => return failed(why),
            };
            // Without the boot id there is no warning of a failure
            // note; the volume is made all the same. A place in object
            // storage is made there first (M2.4c).
            let boot = Now::read().ok().map(|now| now.boot);
            // An encrypted create unlocks and makes its slots with the
            // real KDF, and asks object storage itself (M4.5f step f5).
            let kill_at = create.key.kill_at;
            let mut run = skyzfsd::create::Run {
                kdf: &skyzfs_crypt::Argon2id,
                storage: &mut skyzfsd::create::InStorage,
                not_dumpable: &skyzfs_keys::not_dumpable,
                reached: &|step| skyzfsd::create::reached(kill_at, step),
            };
            skyzfsd::create::create(create, id, boot, &mut run, |remote, size| {
                if create.cache_of_head {
                    skyzfsd::upload::head_within(remote, size)
                } else {
                    skyzfsd::upload::place_within(remote, size)
                }
            })
        }
        Command::Ask(ask) => commands::ask(ask, |path, request, manifest| {
            skyzfsd::control::ask(path, request, manifest, skyzfsd::control::ASK_LIMIT)
        }),
        #[cfg(target_os = "linux")]
        Command::AcceptRefs(accepting) => {
            skyzfsd::accept::accept(accepting, &mut skyzfsd::accept::InWorld::default())
        }
        #[cfg(not(target_os = "linux"))]
        Command::AcceptRefs(_) => failed("accept-refs serves Linux volumes only".into()),
        // A key command makes its slots with the real KDF, and asks
        // object storage itself (M4.5f step f6).
        #[cfg(target_os = "linux")]
        Command::Key(command) => skyzfsd::key::key(
            command,
            &mut skyzfsd::key::Run {
                kdf: &skyzfs_crypt::Argon2id,
                storage: &mut skyzfsd::key::InStorage,
                not_dumpable: &skyzfs_keys::not_dumpable,
            },
        ),
        #[cfg(not(target_os = "linux"))]
        Command::Key(_) => failed("the key commands serve Linux volumes only".into()),
        // `serve` prints for itself: see `main`.
        Command::Serve(_) => failed("serve is run by main".into()),
    }
}

/// A new volume's id: sixteen bytes of /dev/urandom.
fn random_id() -> Result<[u8; 16], String> {
    let mut id = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut source| std::io::Read::read_exact(&mut source, &mut id))
        .map_err(|e| format!("reading /dev/urandom for the volume's id: {e}"))?;
    Ok(id)
}

fn main() -> ExitCode {
    let command = match cli::parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            skyzfsd::to_stderr(&format!("skyzfsd: {error}\n{}\n", cli::usage()));
            return Exit::Usage.code();
        }
    };
    #[cfg(target_os = "linux")]
    if let Command::Serve(serve) = &command {
        return skyzfsd::serve::serve(serve).code();
    }
    let output = run(&command);
    skyzfsd::to_stdout(&output.out);
    skyzfsd::to_stderr(&output.err);
    output.exit.code()
}
