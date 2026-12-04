//! Why the planner leaves a job out of its plan, so that it always runs (checking its own pass
//! when it has inputs), or `None` when it plans the job.
use super::condition;
use crate::runner::runner_oses;
use anyhow::Result;
use cigen::plugin::protocol::JobDefinition;
use cigen::schema::RunnerOs;

/// The reason given for a job whose own `if` calls `failure()`, `always()` or `cancelled()`.
pub(super) const SELF_DECIDED: &str =
    "its `if` calls `failure()`, `always()` or `cancelled()`, so it decides itself when it runs";

/// The reason given for a job on a Windows runner, which checks its own pass.
pub(crate) const WINDOWS_REASON: &str =
    "it runs on Windows, where text files check out with CRLF, so it checks its own pass";

/// Why the planner leaves a job out because of its runner, if it does. The planner, on Linux,
/// would hash LF text where a Windows job checks out CRLF (`core.autocrlf`), so it would never
/// find the job's pass; a runner cigen can't resolve might be Windows.
fn os_reason(job: &JobDefinition) -> Option<&'static str> {
    let oses = runner_oses(job);
    if oses.contains(&Some(RunnerOs::Windows)) {
        Some(WINDOWS_REASON)
    } else if oses.contains(&None) {
        Some(
            "its runner is an expression cigen can't resolve, and on Windows its text would check out with CRLF, so it checks its own pass",
        )
    } else {
        None
    }
}

/// Why the planner leaves a job out, or `None` if it plans it.
pub(super) fn unplanned_reason(
    job: &JobDefinition,
    install_job: Option<&str>,
) -> Result<Option<&'static str>> {
    let own = condition::configured_condition(job)?;
    Ok(if install_job == Some(job.id.as_str()) {
        Some("it builds the cigen the planner runs")
    } else if own.as_deref().is_some_and(condition::decides_itself) {
        // Before the other reasons: such a job mustn't run its needs for them, as a job the
        // planner always runs would (a notify job with `if: failure()` would run every job).
        Some(SELF_DECIDED)
    } else if job.skip_mode != "planner" {
        Some("`skip: in_job`")
    } else if !job.skip_flow {
        Some("it has no inputs to check")
    } else if job.extra.contains_key("strategy") {
        Some("it runs GitHub's own matrix, so each entry checks its own pass")
    } else if let Some(reason) = os_reason(job) {
        Some(reason)
    } else if !job.checkout.is_empty() {
        Some("its checkout options differ from the planner's")
    } else {
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A job with any run on Windows is left out, not only one whose every run is: a GitHub
    /// matrix with one Windows entry among Linux ones counts.
    #[test]
    fn any_windows_run_leaves_a_job_out() {
        let job = |matrix: &str| JobDefinition {
            image: "${{ matrix.os }}".into(),
            extra: [("strategy".to_string(), format!("matrix:\n  os: {matrix}"))]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        assert_eq!(
            os_reason(&job("[ubuntu-latest, windows-latest]")),
            Some(WINDOWS_REASON)
        );
        assert_eq!(
            os_reason(&job("[windows-latest, ubuntu-latest, macos-15]")),
            Some(WINDOWS_REASON)
        );
        assert_eq!(os_reason(&job("[ubuntu-latest, macos-15]")), None);
    }
}
