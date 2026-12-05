//! The planner hashes only on Linux. It must see the files exactly as each job's checkout gives
//! them, or more of them: then a plan that differs from a job's own hash only makes the job run.
//! A planner that sees fewer can skip a job whose inputs changed. On macOS's default
//! case-insensitive filesystem, two tracked paths that differ only in case check out as one file
//! (Unicode-normalized names collide the same way), and a Windows checkout turns text to CRLF.
//! A label can't prove the runner's OS (`self-hosted`, a larger runner's own name), so the
//! planner checks the runner it's on.

/// The OS of the GitHub runner this runs on, when it isn't Linux. `None` off GitHub Actions
/// (a local `cigen plan`, a test), where the runner's OS doesn't apply.
pub(super) fn refused_os() -> Option<String> {
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return None;
    }
    // GitHub's runner sets `RUNNER_OS` (`Linux`, `macOS`, `Windows`) from the machine it runs on.
    let os = std::env::var("RUNNER_OS").unwrap_or_default();
    match os.as_str() {
        "Linux" => None,
        "" => Some(std::env::consts::OS.to_string()),
        _ => Some(os),
    }
}
