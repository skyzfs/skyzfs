//! `serve`'s metrics endpoint (M4.1 part B;
//! `docs/skyzfs-m4-metrics-plan.md` §3): `--metrics-listen IP:PORT` or
//! `--metrics-socket[=PATH]`, off unless given.
//!
//! The text is the status file's, rendered by
//! [`skyzfs_ublk::status::exposition`] from the same [`Status`] the
//! publishing thread writes the file from: that thread keeps each one it
//! makes on the board ([`publish`], [`Board::keep_latest`]), and the
//! endpoint's thread reads the last one kept ([`Board::latest`]), which
//! takes a lock of its own and never the board's, which the queue's thread
//! takes at each post. So the endpoint shows nothing the status does not,
//! as of the status's last write, and a scraper that stalls holds up no
//! request: the responder answers one connection at a time on its own
//! thread, within the limits of [`skyzfs_control::metrics`].
//!
//! The listener is bound at the start, once the run directory is made and
//! before the store is opened or a device touched ([`bind`]): an endpoint
//! that cannot listen refuses the serve (status 1) with nothing to undo.
//! It answers from the status thread's start on; before the first status
//! is made it answers `503`. The volume's label is its directory, made
//! canonical ([`volume_label`]); the start token, read from the volume's
//! directory once the store has written it, is the label `start` of
//! `skyzfs_start_info`.
//!
//! The counters start at 0 at each start of the daemon, as the status
//! file's do, and nothing of them is kept across one: the bytes PUT
//! between the last scrape and a `kill -9` are never seen by a scraper.

use std::io;
use std::path::Path;
use std::sync::Arc;

use skyzfs_control::metrics::{self, At, Bound, Responder};
use skyzfs_ublk::status::{self, Board, Status};

/// Bind where `at` says: a bare `--metrics-socket` at
/// [`metrics::SOCKET`] in `volume_run_dir`. What refuses it, said.
pub fn bind(at: &At, volume_run_dir: &Path) -> Result<Bound, String> {
    let listen = at.listen(|| volume_run_dir.join(metrics::SOCKET));
    metrics::bind(&listen).map_err(|e| format!("the metrics endpoint {listen:?}: {e}"))
}

/// The label `volume`: the volume's directory, canonical where it can be
/// made so (the same directory names the same volume, whatever path the
/// command line gave), and as given otherwise.
pub fn volume_label(dir: &Path) -> String {
    std::fs::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .display()
        .to_string()
}

/// The start token the store wrote in the volume's directory, if it can
/// be read whole.
pub fn start_token(dir: &Path) -> Option<[u8; 16]> {
    let dir = skyzfs_local::fs::FsDir::new(dir).ok()?;
    skyzfs_local::volume::start_token(&dir)
}

/// Answer `bound` with the board's last status kept, for `volume`, with
/// `start` as the start token.
pub fn answer(
    bound: Bound,
    board: Arc<Board>,
    volume: String,
    start: Option<[u8; 16]>,
) -> io::Result<Responder> {
    bound.answer(
        "skyzfsd-metrics",
        Box::new(move || {
            board
                .latest()
                .map(|latest| status::exposition(&latest, &volume, start))
        }),
    )
}

/// What the status thread does with each status it makes: keep it for
/// the endpoint, then write the file at `path`.
pub fn publish(board: &Board, path: &Path, status: Status) -> io::Result<()> {
    board.keep_latest(status);
    status::write(path, &status)
}

#[cfg(test)]
mod tests;
