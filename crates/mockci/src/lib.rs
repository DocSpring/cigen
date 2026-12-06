//! mockci: a small GitHub Actions simulator for testing the workflows cigen generates.
//!
//! It runs real shell steps against real git checkouts, models the parts of the platform
//! that decide whether a job skips (the cache service's scopes, immutability and eviction,
//! artifacts, `if:` expressions, `needs`), and records everything in SQLite. It is not a
//! general-purpose runner: it fails fast on anything it doesn't model, so a test never passes
//! because something was silently ignored. See `internal_docs/MOCK_CI.md`.

mod actions;
mod artifacts;
mod attempt;
mod cache;
mod checks;
mod circleci;
mod db;
mod environments;
mod event;
pub mod expr;
pub mod git;
mod github_context;
mod graph;
mod interrupt;
mod job;
mod job_env;
mod job_if;
mod local_action;
mod oidc;
mod permissions;
mod report;
mod rerun;
mod runner;
pub mod services;
mod shell;
mod sim;
mod state;
pub mod workflow;
mod yaml;

pub use cache::CACHE_PATH_MISSING;
pub use checks::{Check, Checks};
pub use circleci::{CircleciIntegration, PipelineReport};
pub use db::CacheEvent;
pub use event::Event;
pub use oidc::{CircleciOidcClaims, OidcClaims, OidcGrant, OidcProvider};
pub use report::{JobReport, Outcome, RunReport, StepReport};
pub use sim::Simulator;

/// Makes the file at `path` executable. mockci runs only on Unix hosts, but builds everywhere
/// cigen's tests build: on Windows, where nothing is marked executable, it does nothing.
pub(crate) fn make_executable(path: &std::path::Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}
