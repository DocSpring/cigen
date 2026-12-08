//! mockci: a small GitHub Actions simulator for testing the workflows cigen generates.
//!
//! It runs real shell steps against real git checkouts, models the parts of the platform
//! that decide whether a job skips (the cache service's scopes, immutability and eviction,
//! artifacts, `if:` expressions, `needs`), and records everything in SQLite. It is not a
//! general-purpose runner: it fails fast on anything it doesn't model, so a test never passes
//! because something was silently ignored. See `internal_docs/MOCK_CI.md`.

mod actions;
mod api;
mod api_query;
mod api_runs;
mod artifacts;
mod attempt;
mod cache;
mod checks;
mod circleci;
mod db;
mod db_runs;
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
pub mod matrix;
mod oidc;
mod permissions;
#[cfg(test)]
mod process_watch;
mod report;
mod rerun;
mod runner;
pub mod services;
mod shell;
mod sim;
mod sim_api;
mod sim_cache;
mod sim_setup;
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
pub use sim::{Simulator, TokenDefault};

/// Writes `text` to `path` as an executable file, from a child process.
///
/// Linux refuses to run a file that any process holds open for writing ("Text file busy"). A
/// test binary runs tests on many threads, and a thread that starts a command forks while
/// another's file is open: the forked child keeps a copy of the handle until its own `exec`, so a
/// script a test wrote with `std::fs::write` and runs right away can still be open for writing
/// somewhere (#324). Written by a child, the file is never open for writing in this process, so
/// no fork inherits it. Closing the file first, or renaming it into place, wouldn't help: the
/// fork's copy is of the same file.
pub fn write_executable(path: &std::path::Path, text: &str) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use anyhow::Context;
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("sh")
            .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(path)
            .stdin(Stdio::piped())
            .spawn()
            .context("starting sh to write an executable")?;
        let mut stdin = child.stdin.take().context("sh's stdin")?;
        stdin.write_all(text.as_bytes())?;
        drop(stdin);
        anyhow::ensure!(child.wait()?.success(), "couldn't write {}", path.display());
    }
    #[cfg(not(unix))]
    std::fs::write(path, text)?;
    Ok(())
}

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
