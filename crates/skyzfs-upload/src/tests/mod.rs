//! The crate's own tests that reach its plants (the daemon plan's §5.2):
//! a plant is set per thread, in a test build only, so these run here and
//! not under `tests/`. They share `tests/common` with the tests there.

#[path = "../../tests/common/mod.rs"]
mod common;

mod held;
mod plants;
mod reuse;
mod sweep;
