//! mockci: a small GitHub Actions simulator for testing the workflows cigen generates.
//!
//! It runs real shell steps against real git checkouts, models the parts of the platform
//! that decide whether a job skips (the cache service's scopes, immutability and eviction,
//! artifacts, `if:` expressions, `needs`), and records everything in SQLite. It is not a
//! general-purpose runner: it fails fast on anything it doesn't model, so a test never passes
//! because something was silently ignored. See `internal_docs/MOCK_CI.md`.

mod actions;
mod cache;
mod circleci;
mod db;
mod event;
pub mod expr;
pub mod git;
mod job;
mod report;
mod shell;
mod sim;
pub mod workflow;
mod yaml;

pub use circleci::PipelineReport;
pub use db::CacheEvent;
pub use event::Event;
pub use report::{JobReport, Outcome, RunReport, StepReport};
pub use sim::Simulator;
