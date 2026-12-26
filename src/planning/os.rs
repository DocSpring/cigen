//! Jobs the planner leaves out for their runner. A Windows checkout turns LF text into CRLF, but
//! cigen hashes files by git object ID with the settings that decide their checkout bytes
//! (`hashing::files::objects`), so the planner, on Linux, hashes a job on a GitHub-hosted Windows
//! runner as that runner checks out ([`HOSTED_WINDOWS_CHECKOUT`]). Any other Windows runner's
//! config is its owner's, which the planner can't know.
use super::{on_hosted_windows, runner_platforms, runs_in_container};
use crate::plugin::protocol::{JobDefinition, step::StepType};
use crate::schema::RunnerOs;

pub use crate::hashing::HOSTED_WINDOWS_CHECKOUT;

/// The reason given for a job on a Windows runner that isn't GitHub-hosted, which checks its
/// own pass.
pub const WINDOWS_REASON: &str = "it runs on a Windows runner that isn't one of GitHub's hosted images (`windows-latest`, `windows-2025`, `windows-11-arm`); that runner's git config decides its checkout's line endings, which the planner can't see, so it checks its own pass";

/// The reason given for a job whose runner doesn't fix an architecture (STATUS known problem
/// 49). A planned job's pass key names no architecture, since the plan looks it up before a
/// runner picks the job up, so a pass from an x64 machine would be found for an Arm one. Left
/// out, the job checks its own pass, under a key that names `runner.arch`.
pub const ARCH_REASON: &str = "its runner doesn't fix an architecture (a self-hosted label set without `X64` or `ARM64`, a runner group, a label cigen doesn't know, `runner_platform` without one, or `macos-latest`), and a planned pass names none, so a pass from one architecture would skip the job on the other; it checks its own pass, whose key names the architecture (add `X64` or `ARM64` to its labels or the architecture to `runner_platform`, such as `linux-x64`, or pin the macOS version, such as `macos-15`, to plan it)";

/// The reason given for a job on hosted Windows that changes git's line-ending settings itself.
pub const WINDOWS_EOL_REASON: &str = "it runs on Windows and changes git's line-ending settings itself (`core.autocrlf`, `core.eol` or `GIT_CONFIG_*`), so the planner can't hash its checkout, and it checks its own pass";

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

/// [`ARCH_REASON`] for a job whose runs could land on either architecture.
pub(super) fn arch_reason(job: &JobDefinition) -> Option<&'static str> {
    (!super::install::runner_arch_fixed(job)).then_some(ARCH_REASON)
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
        // A GitHub matrix mixing Windows with other systems reads `matrix` in its runner, so
        // `matrix_reason` leaves it out first; here it isn't all hosted Windows either.
        if !on_hosted_windows(job) {
            Some(WINDOWS_REASON)
        } else if sets_line_endings(job) {
            Some(WINDOWS_EOL_REASON)
        } else {
            None
        }
    } else if oses.contains(&None) && runs_in_container(job) {
        Some(CONTAINER_EXPRESSION_REASON)
    } else if oses.contains(&None) {
        Some(
            "its runner is an expression or a runner group cigen can't resolve, which could be a Windows runner whose git config the planner can't see, so it checks its own pass (give it `runner_platform` to plan it)",
        )
    } else {
        None
    }
}

/// Whether `job` may change git's line-ending settings before its checkout: a step or an `env`
/// that names `autocrlf`, `core.eol` or a `GIT_CONFIG_*` variable. The planner hashes with the
/// runner's own settings, so it leaves such a job to check its own pass.
fn sets_line_endings(job: &JobDefinition) -> bool {
    let names = |text: &str| {
        let lower = text.to_ascii_lowercase();
        lower.contains("autocrlf") || lower.contains("core.eol") || lower.contains("git_config")
    };
    let in_map = |map: &std::collections::BTreeMap<String, String>| {
        map.iter().any(|(k, v)| names(k) || names(v))
    };
    // `extra` holds the job's `github:` keys, its `env` among them.
    in_map(&job.env)
        || job.extra.values().any(|value| names(value))
        || job.steps.iter().any(|step| match &step.step_type {
            Some(StepType::Run(run)) => {
                names(&run.command) || in_map(&run.env) || in_map(&run.extra)
            }
            Some(StepType::Uses(uses)) => in_map(&uses.with) || in_map(&uses.extra),
            _ => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GitHub matrix with Windows entries among others is left out: its entries share one
    /// pass, hashed for one checkout. (Its runner reads `matrix`, so the planner leaves it out
    /// before asking this.)
    #[test]
    fn a_matrix_mixing_windows_with_others_is_left_out() {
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
        assert_eq!(os_reason(&job("[windows-latest, windows-11-arm]")), None);
        assert_eq!(os_reason(&job("[ubuntu-latest, macos-15]")), None);
    }

    /// A stated platform plans a job on a runner expression, but a stated Windows one leaves it
    /// out, since the planner can't tell it's a GitHub-hosted image; a runner reading `matrix` leaves it out too.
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

    fn on(runs_on: &str) -> JobDefinition {
        JobDefinition {
            image: "ubuntu-latest".into(),
            extra: [("runs-on".to_string(), runs_on.to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        }
    }

    /// A job on a GitHub-hosted Windows image is planned: the planner hashes it with that
    /// image's git config. A self-hosted Windows runner's config is its owner's, so it stays out.
    #[test]
    fn hosted_windows_is_planned_and_self_hosted_windows_is_not() {
        for label in ["windows-latest", "windows-2022", "windows-11-arm"] {
            assert_eq!(os_reason(&on(label)), None, "{label}");
        }
        assert_eq!(
            os_reason(&on("[self-hosted, windows, X64]")),
            Some(WINDOWS_REASON)
        );
        assert_eq!(
            os_reason(&on("windows-latest-16-cores")),
            Some(WINDOWS_REASON)
        );
    }

    /// A hosted Windows job that may change git's line-ending settings itself is left out: its
    /// checkout isn't the one the planner hashes for.
    #[test]
    fn a_windows_job_that_sets_line_endings_is_left_out() {
        use crate::plugin::protocol::{RunStep, Step};
        let with_step = |command: &str| {
            let mut job = on("windows-latest");
            job.steps.push(Step {
                step_type: Some(StepType::Run(RunStep {
                    command: command.into(),
                    ..Default::default()
                })),
            });
            job
        };
        for command in [
            "git config --global core.autocrlf false",
            "git config --system core.eol lf",
            "echo GIT_CONFIG_COUNT=1 >> $GITHUB_ENV",
        ] {
            assert_eq!(
                os_reason(&with_step(command)),
                Some(WINDOWS_EOL_REASON),
                "{command}"
            );
        }
        assert_eq!(os_reason(&with_step("cargo test")), None);
        let mut env = on("windows-latest");
        env.env.insert(
            "GIT_CONFIG_PARAMETERS".into(),
            "'core.autocrlf=input'".into(),
        );
        assert_eq!(os_reason(&env), Some(WINDOWS_EOL_REASON));
        // The job's `github: { env }` arrives among its passthrough keys.
        let mut github_env = on("windows-latest");
        github_env
            .extra
            .insert("env".into(), "GIT_CONFIG_COUNT: '1'\n".into());
        assert_eq!(os_reason(&github_env), Some(WINDOWS_EOL_REASON));
        // Elsewhere the setting is the job's own business: the planner hashes it as it runs.
        let mut linux = with_step("git config --global core.autocrlf input");
        linux.extra.insert("runs-on".into(), "ubuntu-latest".into());
        assert_eq!(os_reason(&linux), None);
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

    /// A job is planned only when its runner fixes an architecture: by its labels, or by
    /// `runner_platform` (STATUS known problem 49).
    #[test]
    fn a_runner_that_fixes_no_architecture_is_left_out() {
        let job = |runs_on: &str, platform: &str| JobDefinition {
            image: "ubuntu-latest".into(),
            runner_platform: platform.into(),
            extra: [("runs-on".to_string(), runs_on.to_string())]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        for (runs_on, platform) in [
            ("ubuntu-latest", ""),
            ("macos-15", ""),
            ("[self-hosted, linux, X64]", ""),
            ("[self-hosted, linux]", "linux-arm64"),
            ("${{ vars.RUNNER }}", "linux-x64"),
        ] {
            assert_eq!(arch_reason(&job(runs_on, platform)), None, "{runs_on}");
        }
        for (runs_on, platform) in [
            ("macos-latest", ""),
            ("[self-hosted, linux]", ""),
            ("[self-hosted, linux]", "linux"),
            ("${{ vars.RUNNER }}", "linux"),
            ("{ group: big }", "macos"),
        ] {
            assert_eq!(
                arch_reason(&job(runs_on, platform)),
                Some(ARCH_REASON),
                "{runs_on} {platform}"
            );
        }
        let container = JobDefinition {
            image: "rust:latest".into(),
            ..Default::default()
        };
        assert_eq!(arch_reason(&container), None);
    }
}
