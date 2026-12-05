//! Which jobs get a skip flow: the generated steps that hash a job's inputs and skip it when
//! that hash already passed. The core decides, once, and tells the provider
//! (`JobDefinition.skip_flow`); `cigen replay` asks the same question, so its estimate counts a
//! skip only where generated CI could make one.

use crate::schema::{CigenConfig, Job};
use std::collections::BTreeSet;
use std::fmt;

/// On CircleCI, a job with `parallelism` records its pass through a recorder job named with this
/// prefix and its id (`cigen_record_<job>`). The provider writes recorders, and
/// `cigen plan --circleci-continue` leaves one out with its job.
pub const CIRCLECI_RECORDER_PREFIX: &str = "cigen_record_";
/// The variable in a recorder's `environment` naming the job whose pass it records.
pub const CIRCLECI_RECORDS_VAR: &str = "CIGEN_RECORDS";

/// Why a job has no skip flow, so it runs on every commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AlwaysRuns {
    /// Only the GitHub and CircleCI providers generate a skip flow.
    UnsupportedProvider,
    /// The `cigen_install` job builds the cigen every other job uses, so it can't use it first.
    InstallBuilder,
    /// A job with no `inputs` has nothing to hash.
    NoInputs,
    /// A job it needs, directly or further up, always runs (it has no `inputs`, or calls a
    /// reusable workflow), and what that job makes can change on any commit.
    NeedAlwaysRuns,
    /// A GitHub job that calls a reusable workflow runs no steps of its own, and cigen doesn't
    /// hash the workflow it calls.
    ReusableCaller,
}

impl fmt::Display for AlwaysRuns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedProvider => "only GitHub and CircleCI skip jobs",
            Self::InstallBuilder => "it's the `cigen_install` job, which builds cigen",
            Self::NoInputs => "it has no `inputs`",
            Self::NeedAlwaysRuns => "a job it needs always runs",
            Self::ReusableCaller => "it calls a reusable workflow, which cigen doesn't hash",
        })
    }
}

/// Whether `job_id` gets a skip flow when generated for `provider`. The job is looked up in
/// `config`, either as written (a `matrix:` job) or as the core expands it for a provider (one
/// job per matrix instance, whose hash step passes its entry to `cigen hash --matrix`).
pub fn skip_flow(config: &CigenConfig, job_id: &str, provider: &str) -> Result<(), AlwaysRuns> {
    own_skip_flow(config, job_id, provider, &mut BTreeSet::new())
}

/// `skip_flow`, with `seen` the jobs already checked on the way here (the loader rejects cycles
/// in `needs`; this keeps a bug there from recursing forever).
fn own_skip_flow(
    config: &CigenConfig,
    job_id: &str,
    provider: &str,
    seen: &mut BTreeSet<String>,
) -> Result<(), AlwaysRuns> {
    if provider != "github" && provider != "circleci" {
        return Err(AlwaysRuns::UnsupportedProvider);
    }
    let job = config.jobs.get(job_id);
    // `cigen_install` names a config id (`tools/build`), and an expanded job is keyed by the name
    // it's generated as (`build`).
    let config_id = job.and_then(|job| job.config_id.as_deref());
    if config.cigen_install.job() == Some(config_id.unwrap_or(job_id)) {
        return Err(AlwaysRuns::InstallBuilder);
    }
    let Some(job) = job else {
        return Err(AlwaysRuns::NoInputs);
    };
    if provider == "github" && crate::schema::is_reusable_caller(job) {
        return Err(AlwaysRuns::ReusableCaller);
    }
    if job.inputs.is_empty() {
        return Err(AlwaysRuns::NoInputs);
    }
    if !seen.insert(job_id.to_string()) {
        return Ok(());
    }
    needs_skip(config, job, provider, seen)
}

/// Whether every job `job` needs can skip, as a job can only skip when each of them can: it uses
/// what they made. The `cigen_install` job always runs, but every job in job mode needs it for
/// cigen itself, so it doesn't count (it answers `InstallBuilder`). A CircleCI approval job
/// (`type: approval`) has no steps and hands nothing on, so the walk goes through it to its own
/// needs.
fn needs_skip(
    config: &CigenConfig,
    job: &Job,
    provider: &str,
    seen: &mut BTreeSet<String>,
) -> Result<(), AlwaysRuns> {
    for need in &job.needs {
        let result = match config.jobs.get(need) {
            Some(approval) if is_approval(approval) => {
                if seen.insert(need.clone()) {
                    needs_skip(config, approval, provider, seen)
                } else {
                    Ok(())
                }
            }
            _ => own_skip_flow(config, need, provider, seen),
        };
        match result {
            Ok(()) | Err(AlwaysRuns::InstallBuilder) => {}
            Err(_) => return Err(AlwaysRuns::NeedAlwaysRuns),
        }
    }
    Ok(())
}

/// Whether `job` is a CircleCI approval job (`circleci: { type: approval }`).
fn is_approval(job: &Job) -> bool {
    job.circleci
        .as_ref()
        .and_then(|block| block.get("type"))
        .and_then(serde_yaml::Value::as_str)
        == Some("approval")
}

#[cfg(test)]
mod tests {
    use super::{AlwaysRuns, skip_flow};
    use crate::schema::{CigenConfig, CigenInstall, Job, JobMatrix};
    use std::collections::BTreeMap;

    fn job(inputs: &[&str]) -> Job {
        let mut job: Job = serde_yaml::from_str("image: ubuntu-latest").expect("a job");
        job.inputs = inputs.iter().map(|input| input.to_string()).collect();
        job
    }

    fn config(jobs: Vec<(&str, Job)>) -> CigenConfig {
        CigenConfig {
            providers: vec!["github".into()],
            jobs: jobs.into_iter().map(|(id, job)| (id.into(), job)).collect(),
            ..CigenConfig::default()
        }
    }

    #[test]
    fn a_github_job_with_inputs_gets_one() {
        let config = config(vec![("test", job(&["src/**"]))]);
        assert_eq!(skip_flow(&config, "test", "github"), Ok(()));
    }

    #[test]
    fn github_and_circleci_generate_one() {
        let config = config(vec![("test", job(&["src/**"]))]);
        assert_eq!(skip_flow(&config, "test", "circleci"), Ok(()));
        assert_eq!(
            skip_flow(&config, "test", "gitlab"),
            Err(AlwaysRuns::UnsupportedProvider)
        );
    }

    #[test]
    fn a_job_with_no_inputs_always_runs() {
        let config = config(vec![("audit", job(&[]))]);
        assert_eq!(
            skip_flow(&config, "audit", "github"),
            Err(AlwaysRuns::NoInputs)
        );
    }

    #[test]
    fn a_job_that_calls_a_reusable_workflow_always_runs() {
        let mut caller = job(&[]);
        caller.github = Some(serde_yaml::from_str("uses: ./.github/workflows/fuzz.yml").unwrap());
        let config = config(vec![("fuzzing", caller)]);
        assert_eq!(
            skip_flow(&config, "fuzzing", "github"),
            Err(AlwaysRuns::ReusableCaller)
        );
    }

    #[test]
    fn the_install_job_always_runs() {
        let mut config = config(vec![("build_cigen", job(&["src/**"]))]);
        config.cigen_install = CigenInstall::Job("build_cigen".into());
        assert_eq!(
            skip_flow(&config, "build_cigen", "github"),
            Err(AlwaysRuns::InstallBuilder)
        );
    }

    #[test]
    fn a_cigen_matrix_job_skips_as_written_and_expanded() {
        let mut matrix = job(&["src/**"]);
        matrix.matrix = Some(JobMatrix::Dimensions(BTreeMap::from([(
            "rust".to_string(),
            vec!["stable".into()],
        )])));
        let mut instance = job(&["src/**"]);
        instance.matrix_entry = BTreeMap::from([("rust".to_string(), "stable".to_string())]);
        let config = config(vec![("test", matrix), ("test-stable", instance)]);
        for id in ["test", "test-stable"] {
            assert_eq!(skip_flow(&config, id, "github"), Ok(()));
        }
    }

    fn needing(inputs: &[&str], needs: &[&str]) -> Job {
        let mut job = job(inputs);
        job.needs = needs.iter().map(|need| need.to_string()).collect();
        job
    }

    /// A job that needs a job with no `inputs` always runs: that job runs on every commit, and
    /// what it makes can change each time.
    #[test]
    fn a_job_whose_need_always_runs_always_runs() {
        let config = config(vec![
            ("floating", job(&[])),
            ("combine", needing(&["src/**"], &["floating"])),
            ("report", needing(&["docs/**"], &["combine"])),
            ("lint", needing(&["src/**"], &[])),
        ]);
        for id in ["combine", "report"] {
            assert_eq!(
                skip_flow(&config, id, "github"),
                Err(AlwaysRuns::NeedAlwaysRuns),
                "{id}"
            );
        }
        assert_eq!(skip_flow(&config, "lint", "github"), Ok(()));
    }

    /// Every job takes cigen from the `cigen_install` job in job mode, so needing it doesn't
    /// stop a job skipping.
    #[test]
    fn needing_the_install_job_doesnt_stop_a_skip() {
        let mut config = config(vec![
            ("build_cigen", job(&[])),
            ("test", needing(&["src/**"], &["build_cigen"])),
        ]);
        config.cigen_install = CigenInstall::Job("build_cigen".into());
        assert_eq!(skip_flow(&config, "test", "github"), Ok(()));
    }

    /// An instance named like the install job isn't it: the install job is found by its
    /// config id, so a no-inputs job whose instance is called `build_cigen` still stops a skip.
    #[test]
    fn an_instance_named_like_the_install_job_isnt_it() {
        let mut fetch = job(&[]);
        fetch.config_id = Some("fetch".into());
        let mut install = job(&[]);
        install.config_id = Some("build_cigen".into());
        let mut config = config(vec![
            ("build_cigen", fetch),
            ("default_build_cigen", install),
            ("test", needing(&["src/**"], &["build_cigen"])),
        ]);
        config.cigen_install = CigenInstall::Job("build_cigen".into());
        assert_eq!(
            skip_flow(&config, "test", "github"),
            Err(AlwaysRuns::NeedAlwaysRuns)
        );
    }

    fn approval(needs: &[&str]) -> Job {
        let mut job = needing(&[], needs);
        job.circleci = Some(serde_yaml::from_str("type: approval").unwrap());
        job
    }

    /// An approval job has no steps and hands nothing on: the walk goes through it to its needs.
    #[test]
    fn an_approval_job_passes_its_needs_through() {
        let built = config(vec![
            ("build", job(&["src/**"])),
            ("hold", approval(&["build"])),
            ("deploy", needing(&["deploy/**"], &["hold"])),
        ]);
        assert_eq!(skip_flow(&built, "deploy", "circleci"), Ok(()));
        assert_eq!(
            skip_flow(&built, "hold", "circleci"),
            Err(AlwaysRuns::NoInputs)
        );

        // A job without inputs before the approval still makes `deploy` run.
        let config = config(vec![
            ("fetch", job(&[])),
            ("hold", approval(&["fetch"])),
            ("deploy", needing(&["deploy/**"], &["hold"])),
        ]);
        assert_eq!(
            skip_flow(&config, "deploy", "circleci"),
            Err(AlwaysRuns::NeedAlwaysRuns)
        );
    }
}
