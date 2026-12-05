//! Which jobs get a skip flow: the generated steps that hash a job's inputs and skip it when
//! that hash already passed. The core decides, once, and tells the provider
//! (`JobDefinition.skip_flow`); `cigen replay` asks the same question, so its estimate counts a
//! skip only where generated CI could make one.

use crate::schema::CigenConfig;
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
    /// A job it needs, directly or further up, always runs (it has no `inputs`), and what that
    /// job makes can change on any commit.
    NeedAlwaysRuns,
}

impl fmt::Display for AlwaysRuns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedProvider => "only GitHub and CircleCI skip jobs",
            Self::InstallBuilder => "it's the `cigen_install` job, which builds cigen",
            Self::NoInputs => "it has no `inputs`",
            Self::NeedAlwaysRuns => "a job it needs always runs",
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
    if job.inputs.is_empty() {
        return Err(AlwaysRuns::NoInputs);
    }
    // A job uses what the jobs it needs made, so it can skip only if each of them can. The
    // `cigen_install` job always runs, but every job in job mode needs it for cigen itself.
    if !seen.insert(job_id.to_string()) {
        return Ok(());
    }
    for need in &job.needs {
        if config.cigen_install.job() == Some(need.as_str()) {
            continue;
        }
        for id in need_ids(config, need) {
            match own_skip_flow(config, &id, provider, seen) {
                Ok(()) | Err(AlwaysRuns::InstallBuilder) => {}
                Err(_) => return Err(AlwaysRuns::NeedAlwaysRuns),
            }
        }
    }
    Ok(())
}

/// The jobs in `config` that `need` names: the job by that id, or, in a config the core expanded
/// for a provider, every job generated from it (a matrix job's instances, by `config_id`).
fn need_ids(config: &CigenConfig, need: &str) -> Vec<String> {
    if config.jobs.contains_key(need) {
        return vec![need.to_string()];
    }
    config
        .jobs
        .iter()
        .filter(|(_, job)| job.config_id.as_deref() == Some(need))
        .map(|(id, _)| id.clone())
        .collect()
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

    /// A need on a cigen `matrix:` job, as expanded (instances whose `config_id` is the need).
    #[test]
    fn a_need_is_found_through_its_instances() {
        let mut instance = job(&[]);
        instance.config_id = Some("build".into());
        let config = config(vec![
            ("build-stable", instance),
            ("test", needing(&["src/**"], &["build"])),
        ]);
        assert_eq!(
            skip_flow(&config, "test", "github"),
            Err(AlwaysRuns::NeedAlwaysRuns)
        );
    }
}
