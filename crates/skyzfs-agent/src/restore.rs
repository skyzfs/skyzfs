//! The restore and the browse of a published snapshot (work package
//! M3.5; design §5.4, "Restore and clone"): on any node, the snapshot
//! `snap/t` of a volume becomes a pool of its own, at its datasets,
//! names and properties of *t* ([`plan`]), or is shown read-only.
//!
//! The clone's GUIDs are changed offline before the kernel sees it, by
//! the GUID tool in a private mount namespace, from a configuration
//! written from the clone's labels ([`labels`]); what the tool printed
//! is read strictly ([`tool`]).

pub mod labels;
pub mod plan;
pub mod run;
pub mod tool;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;
