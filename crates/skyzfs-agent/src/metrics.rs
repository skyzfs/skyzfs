//! `skyzfs-agent run`'s metrics endpoint (M4.1 part B;
//! `docs/skyzfs-m4-metrics-plan.md` §3): `--metrics-listen IP:PORT` or
//! `--metrics-socket[=PATH]` (bare: [`skyzfs_control::metrics::SOCKET`] in
//! the agent's own directory of the volume, `--dir`), off unless given,
//! with the responder and its limits of [`skyzfs_control::metrics`].
//!
//! It exposes only numbers `run` already holds, as of the end of its last
//! round ([`crate::program::schedule_with`] hands them over after each):
//!
//! | metric | type | what |
//! |---|---|---|
//! | `skyzfs_agent_rounds_total` | counter | the rounds run since this `run` began |
//! | `skyzfs_agent_last_round_failed` | gauge | 1 where an engine call of the last round failed (the round line's `failed`), 0 otherwise and before the first |
//! | `skyzfs_agent_last_round_took_ms` | gauge | how long the last round took (its line's `took_ms`) |
//! | `skyzfs_agent_publishes_under_way` | gauge | the publishes under way in the record at the last round's end (its line's `under_way`; at the start, the record's) |
//! | `skyzfs_agent_scrub_told` | gauge | 1 while the agent has told the daemon `scrub running=yes` and not `no` since, in this process ([`crate::engine::Agent::scrub_told`]) |
//!
//! each with the label `volume`, the volume's directory made canonical.
//! No text is exposed (the failure note, a round's errors, names). The
//! agent does not relay the daemon's metrics: a rig scrapes both. A round
//! has no exit code of its own: `run`'s is the process's, so the plan's
//! "the last round's exit code" is the round's `failed`.

use skyzfs_control::metrics::{Exposition, Type};

/// What `run` exposes, as of the end of its last round.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Figures {
    /// The rounds run since this `run` began.
    pub rounds: u64,
    /// Whether an engine call of the last round failed.
    pub last_round_failed: bool,
    /// How long the last round took, in milliseconds.
    pub last_round_took_ms: u64,
    /// The publishes under way in the record.
    pub under_way: u64,
    /// Whether a scrub's pass-through is told.
    pub scrub_told: bool,
}

/// The endpoint's text of `figures` for `volume`, in the text exposition
/// format, version 0.0.4 (the table in the [module docs](self)).
pub fn exposition(figures: &Figures, volume: &str) -> String {
    let mut text = Exposition::new();
    let labels = [("volume", volume)];
    text.sample(
        "skyzfs_agent_rounds_total",
        Type::Counter,
        &labels,
        figures.rounds,
    );
    for (name, value) in [
        (
            "skyzfs_agent_last_round_failed",
            u64::from(figures.last_round_failed),
        ),
        (
            "skyzfs_agent_last_round_took_ms",
            figures.last_round_took_ms,
        ),
        ("skyzfs_agent_publishes_under_way", figures.under_way),
        ("skyzfs_agent_scrub_told", u64::from(figures.scrub_told)),
    ] {
        text.sample(name, Type::Gauge, &labels, value);
    }
    text.text()
}

#[cfg(test)]
mod tests;
