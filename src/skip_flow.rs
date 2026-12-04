//! Which jobs get a skip flow: the generated steps that hash a job's inputs and skip it when
//! that hash already passed. The core decides, once, and tells the provider
//! (`JobDefinition.skip_flow`); `cigen replay` asks the same question, so its estimate counts a
//! skip only where generated CI could make one.

use crate::schema::CigenConfig;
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
    /// A step uses a directory cigen can't place (a variable, an expression, a glob or a path
    /// outside the project), so it can't tell which files the step uses.
    UnplacedDirectory,
}

impl fmt::Display for AlwaysRuns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::UnsupportedProvider => "only GitHub and CircleCI skip jobs",
            Self::InstallBuilder => "it's the `cigen_install` job, which builds cigen",
            Self::NoInputs => "it has no `inputs`",
            Self::UnplacedDirectory => {
                "a step uses a directory cigen can't place (a variable, an expression, a glob, a path outside the project, or a change of directory it doesn't follow)"
            }
        })
    }
}

/// Whether `job_id` gets a skip flow when generated for `provider`. The job is looked up in
/// `config`, either as written (a `matrix:` job) or as the core expands it for a provider (one
/// job per matrix instance, whose hash step passes its entry to `cigen hash --matrix`).
pub fn skip_flow(config: &CigenConfig, job_id: &str, provider: &str) -> Result<(), AlwaysRuns> {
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
    // Skipping on what cigen could follow, when a step may run files it couldn't, risks a false
    // skip.
    match crate::inputs::unplaced_directories(config, job_id) {
        Ok(unplaced) if unplaced.is_empty() => Ok(()),
        _ => Err(AlwaysRuns::UnplacedDirectory),
    }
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
}
