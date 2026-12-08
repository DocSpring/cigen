//! Jobs the planner leaves out for their runner: on Windows, text checks out with CRLF, so the
//! planner (on Linux) would hash other bytes than the job does.
use super::{runner_platforms, runs_in_container};
use crate::plugin::protocol::JobDefinition;
use crate::schema::RunnerOs;

/// The reason given for a job on a Windows runner, which checks its own pass.
pub const WINDOWS_REASON: &str =
    "it runs on Windows, where text files check out with CRLF, so it checks its own pass";

/// The reason given for a container job on a runner an expression picks: Linux, but on an
/// architecture cigen can't tell, so the planner can't hash what the runner resolves to.
pub const CONTAINER_EXPRESSION_REASON: &str = "it runs in a container on a runner an expression picks, on an architecture cigen can't tell, so it checks its own pass (give it `runner_platform` to plan it)";

/// Why the planner leaves a job out because of its runner, if it does. The planner, on Linux,
/// would hash LF text where a Windows job checks out CRLF (`core.autocrlf`), so it would never
/// find the job's pass; a runner cigen can't resolve might be Windows.
pub(super) fn os_reason(job: &JobDefinition) -> Option<&'static str> {
    os_platform_reason(job).or_else(|| {
        super::runs_on_value(job)?
            .is_err()
            .then_some(UNEVALUATED_REASON)
    })
}

/// The reason given for a job that states `runner_platform` but whose runner reads what the
/// planner can't evaluate (`needs`, `matrix`, `strategy`, `env`, `github.job`), so the planner
/// can't hash what it resolves to.
pub const UNEVALUATED_REASON: &str = "its runner reads a context the planner can't evaluate (only `vars`, `inputs` and `github` are the same in every job), so it checks its own pass";

/// `os_reason` for the runner's OS alone.
fn os_platform_reason(job: &JobDefinition) -> Option<&'static str> {
    let oses: Vec<_> = runner_platforms(job)
        .into_iter()
        .map(|platform| platform.map(|platform| platform.os))
        .collect();
    if oses.contains(&Some(RunnerOs::Windows)) {
        Some(WINDOWS_REASON)
    } else if oses.contains(&None) && runs_in_container(job) {
        Some(CONTAINER_EXPRESSION_REASON)
    } else if oses.contains(&None) {
        Some(
            "its runner is an expression cigen can't resolve, and on Windows its text would check out with CRLF, so it checks its own pass (give it `runner_platform` to plan it)",
        )
    } else {
        None
    }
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

    /// A stated platform plans a job on a runner expression, but a stated Windows one leaves it
    /// out for CRLF, as a Windows label would; a runner reading `matrix` leaves it out too.
    #[test]
    fn a_stated_platform_plans_an_expression_runner_unless_it_is_windows() {
        let job = |runs_on: &str, platform: &str| JobDefinition {
            image: "ubuntu-latest".into(),
            runner_platform: platform.into(),
            extra: [("runs-on".to_string(), runs_on.to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let expression = "${{ fromJSON(vars.RUNNER || '\"ubuntu-latest\"') }}";
        assert_eq!(os_reason(&job(expression, "linux-x64")), None);
        assert_eq!(os_reason(&job(expression, "macos")), None);
        assert_eq!(
            os_reason(&job(expression, "windows-x64")),
            Some(WINDOWS_REASON)
        );
        assert_eq!(
            os_reason(&job("${{ matrix.runner }}", "linux")),
            Some(UNEVALUATED_REASON)
        );
        assert!(os_reason(&job(expression, "")).is_some());
    }

    /// A container job on an expression runner is left out for its architecture: it runs on
    /// Linux, so the reason never names Windows or CRLF.
    #[test]
    fn a_container_job_on_an_expression_runner_is_left_out_for_its_architecture() {
        let job = JobDefinition {
            image: "rust:latest".into(),
            extra: [
                (
                    "runs-on".to_string(),
                    "${{ vars.RUNNER || 'ubuntu-latest' }}".to_string(),
                ),
                ("container".to_string(), "image: rust:latest".to_string()),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        assert_eq!(os_reason(&job), Some(CONTAINER_EXPRESSION_REASON));
        assert!(!CONTAINER_EXPRESSION_REASON.contains("CRLF"));
    }
}
